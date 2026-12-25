
    use super::*;
    use crate::kernel::{CancelToken, KernelOptions};

    fn kernel() -> Kernel {
        Kernel::new(&KernelOptions::default())
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn plane(point: Vec3, outward: Vec3) -> OutwardPlane {
        OutwardPlane { point, outward }
    }

    /// The area of a planar polygon of 3D corners.
    fn area(corners: &[Point3]) -> f64 {
        let mut sum = Vec3::new(0.0, 0.0, 0.0);
        for i in 0..corners.len() {
            sum += corners[i].cross(corners[(i + 1) % corners.len()]);
        }
        sum.length() * 0.5
    }

    #[test]
    fn a_slit_in_an_outline_is_left_out_tip_by_tip() {
        let k = kernel();
        let p = |x: f64, y: f64| v(x, y, 2.0);
        let at = |c: &[(f64, f64)]| c.iter().map(|(x, y)| p(*x, *y)).collect::<Vec<_>>();
        let plate = at(&[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)]);
        assert_eq!(without_slits(&k, &plate).unwrap(), None);
        // A rib 40 long from the edge y = 0, its end closed up on its line: the 100 x 60 plate as
        // it is without the rib.
        let one = at(&[
            (0.0, 0.0),
            (50.0, 0.0),
            (50.0, 40.0),
            (50.0, 40.0),
            (50.0, 0.0),
            (100.0, 0.0),
            (100.0, 60.0),
            (0.0, 60.0),
        ]);
        // Bent at y = 40, and branched there: one arm to x = 80, one to x = 20.
        let bent = at(&[
            (0.0, 0.0),
            (50.0, 0.0),
            (50.0, 40.0),
            (80.0, 40.0),
            (50.0, 40.0),
            (50.0, 0.0),
            (100.0, 0.0),
            (100.0, 60.0),
            (0.0, 60.0),
        ]);
        let branched = at(&[
            (0.0, 0.0),
            (50.0, 0.0),
            (50.0, 40.0),
            (20.0, 40.0),
            (50.0, 40.0),
            (80.0, 40.0),
            (50.0, 40.0),
            (50.0, 0.0),
            (100.0, 0.0),
            (100.0, 60.0),
            (0.0, 60.0),
        ]);
        for slit in [one, bent, branched] {
            assert!((area(&slit) - 6000.0).abs() < 1e-9);
            // Whichever corner the outline starts at, the way round it runs too.
            for start in 0..slit.len() {
                let mut turned = slit.clone();
                turned.rotate_left(start);
                for back in [false, true] {
                    if back {
                        turned.reverse();
                    }
                    let whole = without_slits(&k, &turned).unwrap().unwrap();
                    assert_eq!(whole.len(), 4, "from {start}: {whole:?}");
                    assert!(plate.iter().all(|c| whole.contains(c)), "{whole:?}");
                    assert!(
                        (area(&whole) - 6000.0).abs() < 1e-9,
                        "from {start}: {whole:?}"
                    );
                }
            }
        }
        // Two slits from one side, one from a corner of it, and a corner at x = 80 where no slit
        // opens: the side keeps that one alone, and the outline the corner at its end.
        let more = at(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 30.0),
            (20.0, 0.0),
            (50.0, 0.0),
            (50.0, 40.0),
            (50.0, 0.0),
            (80.0, 0.0),
            (100.0, 0.0),
            (70.0, 30.0),
            (100.0, 0.0),
            (100.0, 60.0),
            (0.0, 60.0),
        ]);
        for start in 0..more.len() {
            let mut turned = more.clone();
            turned.rotate_left(start);
            let whole = without_slits(&k, &turned).unwrap().unwrap();
            assert_eq!(whole.len(), 5, "from {start}: {whole:?}");
            assert!(whole.contains(&p(80.0, 0.0)), "from {start}: {whole:?}");
            assert!(plate.iter().all(|c| whole.contains(c)), "{whole:?}");
        }
        // A notch a thousandth wide is a notch, and a spike as thin is a spike: both stay.
        let notch = at(&[
            (0.0, 0.0),
            (50.0, 0.0),
            (50.0, 40.0),
            (50.001, 40.0),
            (50.001, 0.0),
            (100.0, 0.0),
            (100.0, 60.0),
        ]);
        assert_eq!(without_slits(&k, &notch).unwrap(), None);
        let spike = at(&[(0.0, 0.0), (100.0, 0.0), (0.0, 0.001)]);
        assert_eq!(without_slits(&k, &spike).unwrap(), None);
        // Nothing but a slit is no sheet; too few corners, or one that is no number, is refused.
        let flat = at(&[(0.0, 0.0), (50.0, 0.0), (20.0, 0.0)]);
        assert_eq!(without_slits(&k, &flat).unwrap(), None);
        assert!(without_slits(&k, &plate[..2]).is_err());
        assert!(without_slits(&k, &[p(0.0, 0.0), p(1.0, f64::NAN), p(0.0, 1.0)]).is_err());
    }

    #[test]
    fn two_perpendicular_planes_meet_in_the_line_through_both() {
        // y = 1 and x = 1 meet along the z direction through (1, 1, anything).
        let k = kernel();
        let a = plane(v(5.0, 1.0, 3.0), v(0.0, 1.0, 0.0));
        let b = plane(v(1.0, -4.0, 9.0), v(2.0, 0.0, 0.0));
        let line = planes_meeting(&k, &a, &b).unwrap().unwrap();
        assert!(line.direction.z.abs() > 1.0 - 1e-12, "{line:?}");
        assert!(line.direction.x.abs() < 1e-12 && line.direction.y.abs() < 1e-12);
        assert!(
            (line.point.x - 1.0).abs() < 1e-12 && (line.point.y - 1.0).abs() < 1e-12,
            "{line:?}"
        );
        // At an angle: x + y = 2 and x - y = 0 meet where x = y = 1.
        let s = 0.5_f64.sqrt();
        let c = plane(v(1.0, 1.0, 0.0), v(s, s, 0.0));
        let d = plane(v(7.0, 7.0, 0.0), v(s, -s, 0.0));
        let line = planes_meeting(&k, &c, &d).unwrap().unwrap();
        assert!(
            (line.point.x - 1.0).abs() < 1e-12 && (line.point.y - 1.0).abs() < 1e-12,
            "{line:?}"
        );
    }

    #[test]
    fn parallel_planes_do_not_meet_whichever_way_they_face() {
        let k = kernel();
        let a = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        assert_eq!(
            planes_meeting(&k, &a, &plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0))).unwrap(),
            None
        );
        assert_eq!(
            planes_meeting(&k, &a, &plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, -1.0))).unwrap(),
            None
        );
    }

    #[test]
    fn nearly_parallel_planes_under_no_angular_tolerance_meet_on_both_or_not_at_all() {
        let mut k = kernel();
        k.tolerances.ang_tol_deg = 0.0;
        let zone = k.tolerances.zone_tol_3d;
        // x = 1 and the plane through (1, 0, 0) with normal (1, 2^-27, 0): they meet in the line
        // through (1, 0, 0) along z, which is its point nearest the origin. (1 - c^2 rounds to
        // 0 here, and the old form gave the origin, 1 off the first plane.)
        let a = plane(v(1.0, 0.0, 0.0), v(1.0, 0.0, 0.0));
        let b = plane(v(1.0, 0.0, 0.0), v(1.0, det::powi(2.0_f64, -27), 0.0));
        let line = planes_meeting(&k, &a, &b).unwrap().unwrap();
        assert!((line.point - v(1.0, 0.0, 0.0)).length() < 1e-12, "{line:?}");
        assert!(line.direction.z.abs() > 1.0 - 1e-12, "{line:?}");
        // Whatever the tilt down to the last bits, a line given lies on both planes.
        for e in 20..=60 {
            let t = det::powi(2.0_f64, -e);
            let c = plane(v(3.0, -7.0, 2.0), v(1.0, 1.0, 0.0));
            let d = plane(v(-5.0, 4.0, 9.0), v(1.0 + t, 1.0, 0.0));
            if let Some(l) = planes_meeting(&k, &c, &d).unwrap() {
                for p in [&c, &d] {
                    let n = p.outward.unitize().unwrap();
                    assert!(
                        l.point.distance_along(p.point, n).abs() <= zone,
                        "2^-{e}: {l:?}"
                    );
                }
            }
        }
        // The plane through (M, M, 0) with normal (1, 1, 0) (M = f64::MAX) and z = 0 meet in the
        // line through (M, M, 0) along (1, -1, 0), but its point nearest the origin, (M, M, 0), is
        // built from the offset M·√2, which overflows: the point comes out (inf, inf, NaN), off
        // both planes by NaN. No point can be placed, so none is given.
        let far = plane(v(f64::MAX, f64::MAX, 0.0), v(1.0, 1.0, 0.0));
        let floor = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        assert_eq!(planes_meeting(&k, &far, &floor).unwrap(), None);
    }

    #[test]
    fn an_l_brackets_two_sheets_meet_on_their_joint_line_and_total_the_closed_form() {
        // A 2 mm L bracket, legs 40 and 30 mm outside, 20 mm wide (profile (0,0) (40,0) (40,2)
        // (2,2) (2,30) (0,30), extruded along z). Leg A's halfway plane is y = 1: its faces
        // y = 0 (x 0..40) and y = 2 (x 2..40) share x 2..40. Leg B's is x = 1: faces x = 0 (y
        // 0..30) and x = 2 (y 2..30) share y 2..30.
        let k = kernel();
        let sheet_a = [
            v(2.0, 1.0, 0.0),
            v(40.0, 1.0, 0.0),
            v(40.0, 1.0, 20.0),
            v(2.0, 1.0, 20.0),
        ];
        let sheet_b = [
            v(1.0, 2.0, 0.0),
            v(1.0, 30.0, 0.0),
            v(1.0, 30.0, 20.0),
            v(1.0, 2.0, 20.0),
        ];
        let joint = planes_meeting(
            &k,
            &plane(v(0.0, 1.0, 0.0), v(0.0, 1.0, 0.0)),
            &plane(v(1.0, 0.0, 0.0), v(1.0, 0.0, 0.0)),
        )
        .unwrap()
        .unwrap();
        // Before: 38 x 20 and 28 x 20.
        assert!((area(&sheet_a) - 760.0).abs() < 1e-9 && (area(&sheet_b) - 560.0).abs() < 1e-9);
        // The edges at x = 2 (corner 3 to corner 0) and y = 2 (corner 3 to corner 0) move on.
        let a = moved(move_edge_onto_line(&k, &sheet_a, 3, &joint).unwrap());
        let b = moved(move_edge_onto_line(&k, &sheet_b, 3, &joint).unwrap());
        assert!(
            a.iter().any(|p| (p.x - 1.0).abs() < 1e-12
                && (p.y - 1.0).abs() < 1e-12
                && p.z.abs() < 1e-12),
            "{a:?}"
        );
        assert!(
            b.iter().any(|p| (p.x - 1.0).abs() < 1e-12
                && (p.y - 1.0).abs() < 1e-12
                && (p.z - 20.0).abs() < 1e-12),
            "{b:?}"
        );
        assert!((area(&a) - 780.0).abs() < 1e-9, "{}", area(&a));
        assert!((area(&b) - 580.0).abs() < 1e-9, "{}", area(&b));
        assert!((area(&a) + area(&b) - 1360.0).abs() < 1e-9);
    }

    #[test]
    fn an_edge_past_the_line_is_trimmed_back_to_it() {
        // A sheet 40 x 20 in z = 0; a wall stands on the line x = 5: the sheet is trimmed to 35.
        let k = kernel();
        let sheet = [
            v(0.0, 0.0, 0.0),
            v(40.0, 0.0, 0.0),
            v(40.0, 20.0, 0.0),
            v(0.0, 20.0, 0.0),
        ];
        let wall = Line3 {
            point: v(5.0, 0.0, 0.0),
            direction: v(0.0, 1.0, 0.0),
        };
        let trimmed = moved(move_edge_onto_line(&k, &sheet, 3, &wall).unwrap());
        assert!((area(&trimmed) - 700.0).abs() < 1e-9, "{trimmed:?}");
    }

    #[test]
    fn an_edge_that_cannot_move_onto_the_line_is_none_and_nonsense_is_refused() {
        let k = kernel();
        let sheet = [
            v(0.0, 0.0, 0.0),
            v(40.0, 0.0, 0.0),
            v(40.0, 20.0, 0.0),
            v(0.0, 20.0, 0.0),
        ];
        // The edge at x = 0 is not parallel to a line along x.
        let across = Line3 {
            point: v(5.0, 0.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        assert_eq!(
            move_edge_onto_line(&k, &sheet, 3, &across).unwrap(),
            EdgeMove::NotParallel
        );
        // A line out of the sheet's plane does not meet its neighbouring edges.
        let off = Line3 {
            point: v(5.0, 0.0, 3.0),
            direction: v(0.0, 1.0, 0.0),
        };
        assert!(move_edge_onto_line(&k, &sheet, 3, &off).is_err());
        // Index past the corners, too few corners, non-finite input.
        let on = Line3 {
            point: v(5.0, 0.0, 0.0),
            direction: v(0.0, 1.0, 0.0),
        };
        assert!(move_edge_onto_line(&k, &sheet, 4, &on).is_err());
        assert!(move_edge_onto_line(&k, &sheet, usize::MAX, &on).is_err());
        // The last edge (corner 3 back to corner 0) wraps round and is the one that moves.
        assert!(matches!(
            move_edge_onto_line(&k, &sheet, 3, &on).unwrap(),
            EdgeMove::Moved(_)
        ));
        assert!(move_edge_onto_line(&k, &sheet[..2], 0, &on).is_err());
        let nan = [v(f64::NAN, 0.0, 0.0), sheet[1], sheet[2], sheet[3]];
        assert!(move_edge_onto_line(&k, &nan, 3, &on).is_err());
        let nan_line = Line3 {
            point: v(0.0, f64::INFINITY, 0.0),
            direction: v(0.0, 1.0, 0.0),
        };
        assert!(move_edge_onto_line(&k, &sheet, 3, &nan_line).is_err());
    }

    /// The corners of a move that was made.
    fn moved(m: EdgeMove) -> Vec<Point3> {
        match m {
            EdgeMove::Moved(corners) => corners,
            other => panic!("not moved: {other:?}"),
        }
    }

    /// A 40 x 20 sheet in z = 0, its corners anticlockwise from the origin.
    fn plate() -> [Point3; 4] {
        [
            v(0.0, 0.0, 0.0),
            v(40.0, 0.0, 0.0),
            v(40.0, 20.0, 0.0),
            v(0.0, 20.0, 0.0),
        ]
    }

    fn segment(a: Point3, b: Point3) -> Along {
        Along::Segment([a, b])
    }

    #[test]
    fn a_side_lies_along_a_longer_edge_it_is_part_of_either_way_round() {
        let k = kernel();
        let sheet = plate();
        // The bottom side, x 0..40 at y = 0, lies within an edge from x = -5 to 45 seen either
        // way; the side x = 40 lies along none of it.
        let long = segment(v(-5.0, 0.0, 0.0), v(45.0, 0.0, 0.0));
        assert_eq!(sides_along(&k, &sheet, &long, 1e-6).unwrap(), vec![0]);
        let back = segment(v(45.0, 0.0, 0.0), v(-5.0, 0.0, 0.0));
        assert_eq!(sides_along(&k, &sheet, &back, 1e-6).unwrap(), vec![0]);
        // An edge shorter than the side: the side runs past its ends, so it is not along it.
        let short = segment(v(10.0, 0.0, 0.0), v(30.0, 0.0, 0.0));
        assert!(sides_along(&k, &sheet, &short, 1e-6).unwrap().is_empty());
        // Ends past the edge's within the slack still count; past it they do not.
        let near = segment(v(0.001, 0.0, 0.0), v(39.999, 0.0, 0.0));
        assert_eq!(sides_along(&k, &sheet, &near, 1e-2).unwrap(), vec![0]);
        assert!(sides_along(&k, &sheet, &near, 1e-4).unwrap().is_empty());
        // Off the edge's line by more than the slack: not along it.
        let off = segment(v(-5.0, 0.01, 0.0), v(45.0, 0.01, 0.0));
        assert!(sides_along(&k, &sheet, &off, 1e-3).unwrap().is_empty());
        assert_eq!(sides_along(&k, &sheet, &off, 2e-2).unwrap(), vec![0]);
    }

    #[test]
    fn sides_on_a_whole_line_are_found_wherever_they_lie_on_it() {
        let k = kernel();
        // An L-shaped polygon with two sides on y = 0 (x 0..10 and x 20..30).
        let l = [
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 5.0, 0.0),
            v(20.0, 5.0, 0.0),
            v(20.0, 0.0, 0.0),
            v(30.0, 0.0, 0.0),
            v(30.0, 10.0, 0.0),
            v(0.0, 10.0, 0.0),
        ];
        let line = Along::Line(Line3 {
            point: v(100.0, 0.0, 0.0),
            direction: v(-3.0, 0.0, 0.0),
        });
        assert_eq!(sides_along(&k, &l, &line, 1e-9).unwrap(), vec![0, 4]);
        // A line crossing the sides, not along them: none.
        let across = Along::Line(Line3 {
            point: v(5.0, 0.0, 0.0),
            direction: v(0.0, 1.0, 0.0),
        });
        assert!(sides_along(&k, &l, &across, 1e-9).unwrap().is_empty());
    }

    #[test]
    fn an_edge_seen_as_a_point_has_no_side_along_it() {
        // A wall's edge square to the halfway plane is seen there as a point: no side, no error.
        let k = kernel();
        let point = segment(v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0));
        assert!(sides_along(&k, &plate(), &point, 1e-6).unwrap().is_empty());
        let within_slack = segment(v(0.0, 0.0, 0.0), v(1e-7, 0.0, 0.0));
        assert!(sides_along(&k, &plate(), &within_slack, 1e-6)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn sides_along_refuses_nonsense() {
        let k = kernel();
        let edge = segment(v(0.0, 0.0, 0.0), v(40.0, 0.0, 0.0));
        let sheet = plate();
        assert!(sides_along(&k, &sheet[..2], &edge, 1e-6).is_err());
        let nan = [v(f64::NAN, 0.0, 0.0), sheet[1], sheet[2], sheet[3]];
        assert!(sides_along(&k, &nan, &edge, 1e-6).is_err());
        let far = segment(v(0.0, 0.0, 0.0), v(f64::INFINITY, 0.0, 0.0));
        assert!(sides_along(&k, &sheet, &far, 1e-6).is_err());
        assert!(sides_along(&k, &sheet, &edge, -1.0).is_err());
        assert!(sides_along(&k, &sheet, &edge, f64::NAN).is_err());
        let still = Along::Line(Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(0.0, 0.0, 0.0),
        });
        assert!(sides_along(&k, &sheet, &still, 1e-6).is_err());
    }

    #[test]
    fn an_edge_no_longer_than_the_slack_matches_no_side() {
        // A square 1 x 1 and a slack of 2: its left side (x = 0) is within the slack of the edge
        // along its right side, (1, 0)-(1, 1), so a match there could be either side. An edge no
        // longer than the slack matches none; with a slack of 1e-6 the right side matches.
        let k = kernel();
        let square = [
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
        ];
        let right = segment(v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0));
        assert!(sides_along(&k, &square, &right, 2.0).unwrap().is_empty());
        assert_eq!(sides_along(&k, &square, &right, 1e-6).unwrap(), vec![1]);
    }

    #[test]
    fn a_segment_too_long_to_measure_is_refused_not_unmatched() {
        // Ends at x = -1e308 and 1e308, each finite: their difference overflows, so whether the
        // plate's bottom side lies within it cannot be read. Refused, not "no side".
        let k = kernel();
        let huge = segment(v(-1e308, 0.0, 0.0), v(1e308, 0.0, 0.0));
        assert!(sides_along(&k, &plate(), &huge, 1e-6).is_err());
    }

    #[test]
    fn a_move_through_a_notch_crosses_the_outline_and_is_not_made() {
        // A square 10 x 10 with a notch 4 wide cut down from its top to y = 3 (sides 3 and 5 at
        // x = 7 and x = 3). The bottom moved up to y = 2 stays below the notch: made, its corners
        // at (0, 2) and (10, 2). Moved to y = 5 it would run through the notch, crossing side 3
        // (x = 7, y 3..10) at (7, 5): not made.
        let k = kernel();
        let notched = [
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            v(7.0, 10.0, 0.0),
            v(7.0, 3.0, 0.0),
            v(3.0, 3.0, 0.0),
            v(3.0, 10.0, 0.0),
            v(0.0, 10.0, 0.0),
        ];
        let at = |y: f64| Line3 {
            point: v(0.0, y, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let low = moved(move_edge_onto_line(&k, &notched, 0, &at(2.0)).unwrap());
        assert!((low[0] - v(0.0, 2.0, 0.0)).length() < 1e-12, "{low:?}");
        assert!((low[1] - v(10.0, 2.0, 0.0)).length() < 1e-12, "{low:?}");
        assert_eq!(
            move_edge_onto_line(&k, &notched, 0, &at(5.0)).unwrap(),
            EdgeMove::Crosses { side: 3 }
        );
    }

    #[test]
    fn a_move_meets_its_neighbours_on_the_directions_unitize_gives_to_the_last_bit() {
        // The trapezium (0, 0), (10, 0), (13, 1), (-3, 1): its bottom moved onto y = -0.7 meets
        // the side from (-3, 1) along (3, -1) at x = -3 + 3 * 1.7 = 2.1, and the side from
        // (10, 0) along (3, 1) at x = 10 - 3 * 0.7 = 7.9. Each corner is the crossing on a
        // direction made unit by `Vec3::unitize`, as every move made it before #24285, so a
        // square-capped wall keeps its sheet to the last bit: (2.0999999999999988,
        // -0.6999999999999997) and (7.9, -0.7000000000000001). Scaled by their largest coordinate
        // first (`Vec3::length_and_unit`), (3, -1) and (3, 1) round to other units and the
        // corners to (2.1000000000000005, -0.7000000000000002) and (7.8999999999999995, ...).
        let polygon = [
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(13.0, 1.0, 0.0),
            v(-3.0, 1.0, 0.0),
        ];
        let line = Line3 {
            point: v(0.0, -0.7, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let got = moved(move_edge_onto_line(&kernel(), &polygon, 0, &line).unwrap());
        for (g, w) in got.iter().zip([v(2.1, -0.7, 0.0), v(7.9, -0.7, 0.0)]) {
            assert!((*g - w).length() < 1e-12, "{got:?}");
        }
        assert_eq!(
            got,
            vec![
                v(2.0999999999999988, -0.6999999999999997, 0.0),
                v(7.9, -0.7000000000000001, 0.0),
                polygon[2],
                polygon[3],
            ]
        );
    }

    #[test]
    fn a_move_under_no_angular_tolerance_beside_a_nearly_parallel_side_is_made() {
        // With no angular tolerance, the side from (-1, 1e-13) to (0, 0) beside the bottom of
        // (0, 0), (10, 0), (10, 10), (-1, 1e-13) crosses the x axis (their cross has length
        // 1e-13, not zero). Moving the bottom onto the x axis, where it lies already, meets its
        // corners there again: (0, 0) (the side through (-1, 1e-13) with slope -1e-13 meets y = 0
        // at x = 0) and (10, 0). The plane's normal from that cross, 1e-13 long, is below
        // `Vec3::unitize`'s cutoff (a squared length of 1e-24) but is a direction.
        let mut k = kernel();
        k.tolerances.ang_tol_deg = 0.0;
        let polygon = [
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            v(-1.0, 1e-13, 0.0),
        ];
        let x_axis = Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let got = moved(move_edge_onto_line(&k, &polygon, 0, &x_axis).unwrap());
        for (g, w) in got.iter().zip(polygon) {
            assert!((*g - w).length() < 1e-12, "{got:?}");
        }
        assert_eq!(got.len(), 4);
    }

    #[test]
    fn a_side_beside_the_move_parallel_to_the_line_is_not_parallel() {
        // The bottom of a 10 x 10 square split at (5, 0): side 1, x 5..10, is parallel to y = 1,
        // but side 0 beside it (x 0..5 at y = 0) is too, so its corner has nowhere to slide.
        let k = kernel();
        let split = [
            v(0.0, 0.0, 0.0),
            v(5.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            v(0.0, 10.0, 0.0),
        ];
        let line = Line3 {
            point: v(0.0, 1.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        assert_eq!(
            move_edge_onto_line(&k, &split, 1, &line).unwrap(),
            EdgeMove::NotParallel
        );
    }

    #[test]
    fn the_sides_on_a_line_within_the_zone_tolerance_are_found() {
        // The left side, x = 0 (corner 3 to 0), on the line x = 0 and on lines 1e-6 either side
        // (within the zone tolerance): on it. 1e-4 out it is not, and a move puts it there: the
        // sheet grows by 20e-4.
        let k = kernel();
        let sheet = plate();
        let at = |x: f64| Line3 {
            point: v(x, 7.0, 0.0),
            direction: v(0.0, -2.0, 0.0),
        };
        for x in [0.0, 1e-6, -1e-6] {
            assert_eq!(sides_on_line(&k, &sheet, &at(x)).unwrap(), vec![3], "{x}");
        }
        assert!(sides_on_line(&k, &sheet, &at(-1e-4)).unwrap().is_empty());
        // Only one end on it: not on it.
        let slant = Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(0.01, 1.0, 0.0),
        };
        assert!(sides_on_line(&k, &sheet, &slant).unwrap().is_empty());
        let grown = moved(move_edge_onto_line(&k, &sheet, 3, &at(-1e-4)).unwrap());
        assert!(
            (area(&grown) - (800.0 + 20.0 * 1e-4)).abs() < 1e-9,
            "{grown:?}"
        );
        // Nonsense is refused.
        assert!(sides_on_line(&k, &sheet[..2], &at(0.0)).is_err());
        let still = Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(0.0, 0.0, 0.0),
        };
        assert!(sides_on_line(&k, &sheet, &still).is_err());
    }

    #[test]
    fn a_move_past_where_the_sides_beside_it_cross_is_not_made() {
        // A trapezoid narrowing upward, its top side from (4, 10) to (6, 10), the sides beside it
        // meeting at (5, 12.5). Moved to y = 12 the top shrinks to 0.4 wide: made. Moved to
        // y = 15 its corners would slide past each other to (6, 15) and (4, 15), the top turned
        // round: not made.
        let k = kernel();
        let sheet = [
            v(0.0, 0.0, 0.0),
            v(4.0, 10.0, 0.0),
            v(6.0, 10.0, 0.0),
            v(10.0, 0.0, 0.0),
        ];
        let at = |y: f64| Line3 {
            point: v(0.0, y, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let top = moved(move_edge_onto_line(&k, &sheet, 1, &at(12.0)).unwrap());
        assert!((top[1] - v(4.8, 12.0, 0.0)).length() < 1e-12, "{top:?}");
        assert!((top[2] - v(5.2, 12.0, 0.0)).length() < 1e-12, "{top:?}");
        assert_eq!(
            move_edge_onto_line(&k, &sheet, 1, &at(15.0)).unwrap(),
            EdgeMove::Folds { side: 1 }
        );
        // A narrow one, its top 0.001 wide: moved to y = 2.1 the top would turn round by 0.0012
        // (its corners to x = 0.0021 and 0.0009), past the zone tolerance: not made, however
        // short the side.
        let narrow = [
            v(0.0, 0.0, 0.0),
            v(0.001, 1.0, 0.0),
            v(0.002, 1.0, 0.0),
            v(0.003, 0.0, 0.0),
        ];
        assert_eq!(
            move_edge_onto_line(&k, &narrow, 1, &at(2.1)).unwrap(),
            EdgeMove::Folds { side: 1 }
        );
    }

    #[test]
    fn a_move_that_would_fold_the_sheet_is_not_made() {
        // Moving the left side of the 40 x 20 sheet to x = 45 turns the bottom and top sides
        // round past their far corners (x = 40): not made. To x = 40 the sheet closes up to
        // nothing (no fold); to x = 30 it is trimmed to 10 x 20.
        let k = kernel();
        let sheet = plate();
        let at = |x: f64| Line3 {
            point: v(x, 0.0, 0.0),
            direction: v(0.0, 1.0, 0.0),
        };
        assert_eq!(
            move_edge_onto_line(&k, &sheet, 3, &at(45.0)).unwrap(),
            EdgeMove::Folds { side: 2 }
        );
        let closed = moved(move_edge_onto_line(&k, &sheet, 3, &at(40.0)).unwrap());
        assert!(area(&closed) < 1e-9, "{closed:?}");
        let trimmed = moved(move_edge_onto_line(&k, &sheet, 3, &at(30.0)).unwrap());
        assert!((area(&trimmed) - 200.0).abs() < 1e-9, "{trimmed:?}");
        // The bottom side moved up past the top (y = 25) turns the left side (corner 3 to 0)
        // round, the side before it, which is looked at first.
        let up = Line3 {
            point: v(0.0, 25.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        assert_eq!(
            move_edge_onto_line(&k, &sheet, 0, &up).unwrap(),
            EdgeMove::Folds { side: 3 }
        );
    }

    #[test]
    fn a_side_beside_one_closed_up_is_not_moved_and_says_which() {
        // A rib's sheet whose top side an earlier joint moved onto its foot's line: the two
        // short sides have no length. Moving one of them is Collapsed on that side, and moving
        // the foot is Collapsed on the side before it.
        let k = kernel();
        let closed = [
            v(0.0, 0.0, 0.0),
            v(40.0, 0.0, 0.0),
            v(40.0, 0.0, 0.0),
            v(0.0, 0.0, 0.0),
        ];
        let end = Line3 {
            point: v(45.0, 0.0, 0.0),
            direction: v(0.0, 1.0, 0.0),
        };
        assert_eq!(
            move_edge_onto_line(&k, &closed, 1, &end).unwrap(),
            EdgeMove::Collapsed { side: 1 }
        );
        let foot = Line3 {
            point: v(0.0, -2.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        assert_eq!(
            move_edge_onto_line(&k, &closed, 0, &foot).unwrap(),
            EdgeMove::Collapsed { side: 3 }
        );
    }

    #[test]
    fn a_side_at_an_angle_to_the_line_is_not_parallel_whichever_way() {
        let k = kernel();
        let sheet = plate();
        // 1 degree off the left side's direction, through a point away from it: not parallel.
        let tilt = Line3 {
            point: v(-3.0, 0.0, 0.0),
            direction: v(
                det::sin(1.0_f64.to_radians()),
                det::cos(1.0_f64.to_radians()),
                0.0,
            ),
        };
        assert_eq!(
            move_edge_onto_line(&k, &sheet, 3, &tilt).unwrap(),
            EdgeMove::NotParallel
        );
        // A quarter degree off (inside the half-degree tolerance) it moves, as main moved it.
        let slight = Line3 {
            point: v(-3.0, 10.0, 0.0),
            direction: v(
                det::sin(0.25_f64.to_radians()),
                det::cos(0.25_f64.to_radians()),
                0.0,
            ),
        };
        assert!(matches!(
            move_edge_onto_line(&k, &sheet, 3, &slight).unwrap(),
            EdgeMove::Moved(_)
        ));
    }

    /// The distance of `p` from the z axis.
    fn off_z(p: Point3) -> f64 {
        (p.x * p.x + p.y * p.y).sqrt()
    }

    #[test]
    fn a_plane_square_to_a_cylinder_meets_it_in_a_circle_of_its_radius() {
        // A tube's halfway cylinder (radius 9 about z) and a plate's halfway plane z = 2.
        let k = kernel();
        let plane = plane(v(5.0, 7.0, 2.0), v(0.0, 0.0, -1.0));
        let Some(PlaneCylinder::Ellipse {
            ellipse,
            square,
            tilted,
        }) = plane_meets_cylinder(&k, &plane, v(0.0, 0.0, -30.0), v(0.0, 0.0, 3.0), 9.0).unwrap()
        else {
            panic!("no circle");
        };
        assert!(square && !tilted);
        assert!(
            (ellipse.centre - v(0.0, 0.0, 2.0)).length() < 1e-12,
            "{ellipse:?}"
        );
        assert!((ellipse.major.length() - 9.0).abs() < 1e-12);
        assert!((ellipse.minor.length() - 9.0).abs() < 1e-12);
        assert!(ellipse.major.dot(ellipse.minor).abs() < 1e-12);
        assert!(ellipse.major.z.abs() < 1e-12 && ellipse.minor.z.abs() < 1e-12);
    }

    #[test]
    fn a_tilted_plane_meets_a_cylinder_in_an_ellipse_of_radius_over_cosine() {
        // A bore of radius 3 along z through the plane tilted 30 degrees about y through
        // (0, 0, 1): semi-axes 3 and 3 / cos 30, area 9 pi / cos 30.
        let k = kernel();
        // sin 30° and cos 30°, closed form.
        let (s, c) = (0.5, 3f64.sqrt() / 2.0);
        let tilted = plane(v(0.0, 0.0, 1.0), v(s, 0.0, c));
        let Some(PlaneCylinder::Ellipse {
            ellipse, square, ..
        }) = plane_meets_cylinder(&k, &tilted, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 3.0).unwrap()
        else {
            panic!("no ellipse");
        };
        assert!(!square);
        assert!((ellipse.centre - v(0.0, 0.0, 1.0)).length() < 1e-12);
        assert!((ellipse.minor.length() - 3.0).abs() < 1e-12);
        assert!((ellipse.major.length() - 3.0 / c).abs() < 1e-12);
        // Every point of it lies on the cylinder and in the plane.
        for i in 0..16 {
            let t = f64::from(i) * TAU / 16.0;
            let (sin_t, cos_t) = det::sin_cos(t);
            let p = ellipse.centre + (ellipse.major * cos_t) + (ellipse.minor * sin_t);
            assert!((off_z(p) - 3.0).abs() < 1e-12, "{p:?}");
            assert!(
                p.distance_along(tilted.point, tilted.outward).abs() < 1e-12,
                "{p:?}"
            );
        }
    }

    #[test]
    fn a_plane_along_the_axis_meets_a_cylinder_in_two_lines_one_or_none() {
        // A rib's halfway plane x = 0 and a tube's halfway cylinder of radius 9 about z: the
        // lines along z through (0, 9) and (0, -9). x = 9 touches it; x = 10 misses it.
        let k = kernel();
        let rib = plane(v(0.0, 4.0, 0.0), v(1.0, 0.0, 0.0));
        let Some(PlaneCylinder::Lines(lines)) =
            plane_meets_cylinder(&k, &rib, v(0.0, 0.0, 5.0), v(0.0, 0.0, -1.0), 9.0).unwrap()
        else {
            panic!("no lines");
        };
        assert_eq!(lines.len(), 2);
        let mut ys: Vec<f64> = lines.iter().map(|l| l.point.y).collect();
        ys.sort_by(f64::total_cmp);
        assert!(
            (ys[0] + 9.0).abs() < 1e-12 && (ys[1] - 9.0).abs() < 1e-12,
            "{lines:?}"
        );
        assert!(lines
            .iter()
            .all(|l| l.point.x.abs() < 1e-12 && l.direction.z.abs() > 1.0 - 1e-12));
        let touching = plane(v(9.0, 0.0, 0.0), v(1.0, 0.0, 0.0));
        let one = plane_meets_cylinder(&k, &touching, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 9.0);
        assert!(matches!(one.unwrap(), Some(PlaneCylinder::Lines(l)) if l.len() == 1));
        let apart = plane(v(10.0, 0.0, 0.0), v(1.0, 0.0, 0.0));
        let none = plane_meets_cylinder(&k, &apart, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 9.0);
        assert_eq!(none.unwrap(), None);
        // Nonsense is refused.
        let zero = plane_meets_cylinder(&k, &rib, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 0.0);
        assert!(zero.is_err());
        let nan = plane_meets_cylinder(&k, &rib, v(f64::NAN, 0.0, 0.0), v(0.0, 0.0, 1.0), 1.0);
        assert!(nan.is_err());
    }

    /// The rational quadratic arc's point at `t`.
    fn conic_at(q: &Conic2, t: f64) -> [f64; 2] {
        let (b0, b1, b2) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * q.w, t * t);
        let d = b0 + b1 + b2;
        [
            (b0 * q.a[0] + b1 * q.apex[0] + b2 * q.b[0]) / d,
            (b0 * q.a[1] + b1 * q.apex[1] + b2 * q.b[1]) / d,
        ]
    }

    #[test]
    fn an_ellipse_reads_in_a_frame_as_four_exact_quarters_counter_clockwise() {
        // The tilted bore's ellipse above (semi-axes 3 / cos 30 along x', 3 along y) read in the
        // frame of the plane z = 1 (axes x and -y, so that the minor axis turns clockwise there):
        // dropped onto it, the ellipse x² / (3 / cos 30 · cos 30)² + y² / 9 = 1, a circle of 3.
        let k = kernel();
        // sin 30° and cos 30°, closed form.
        let (s, c) = (0.5, 3f64.sqrt() / 2.0);
        let tilted = plane(v(0.0, 0.0, 1.0), v(s, 0.0, c));
        let Some(PlaneCylinder::Ellipse { ellipse, .. }) =
            plane_meets_cylinder(&k, &tilted, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 3.0).unwrap()
        else {
            panic!("no ellipse");
        };
        let frame = Frame {
            origin: v(1.0, 2.0, 1.0),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, -1.0, 0.0),
        };
        let quarters = ellipse_in_frame(&frame, &ellipse).unwrap();
        // Closed, each quarter ending where the next starts.
        for k in 0..4 {
            assert_eq!(quarters[k].b, quarters[(k + 1) % 4].a);
        }
        // Every point lies 3 from the centre, (-1, 2) in the frame.
        for q in &quarters {
            for i in 0..=8 {
                let [x, y] = conic_at(q, f64::from(i) / 8.0);
                let r = ((x + 1.0) * (x + 1.0) + (y - 2.0) * (y - 2.0)).sqrt();
                assert!((r - 3.0).abs() < 1e-12, "{q:?} {x} {y}");
            }
        }
        // Counter-clockwise: the shoelace sum of the quarters' ends and apexes is positive.
        let turn: f64 = quarters
            .iter()
            .map(|q| q.a[0] * q.b[1] - q.b[0] * q.a[1])
            .sum();
        assert!(turn > 0.0);
        // In the tilted plane's own frame, it is the ellipse itself: a point a quarter of the
        // way along the first quarter lies on x² / a² + y² / b² = 1.
        let own = Frame {
            origin: v(0.0, 0.0, 1.0),
            x: v(c, 0.0, -s),
            y: v(0.0, 1.0, 0.0),
        };
        let quarters = ellipse_in_frame(&own, &ellipse).unwrap();
        let (a, b) = (3.0 / c, 3.0);
        for q in &quarters {
            let [x, y] = conic_at(q, 0.25);
            assert!(
                (x * x / (a * a) + y * y / (b * b) - 1.0).abs() < 1e-12,
                "{x} {y}"
            );
        }
        // Edge-on to the frame's plane: refused.
        let side = Frame {
            origin: v(0.0, 0.0, 0.0),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, 0.0, 1.0),
        };
        let flat = Ellipse3 {
            centre: v(0.0, 0.0, 0.0),
            major: v(0.0, 2.0, 0.0),
            minor: v(0.0, 0.0, 0.0),
        };
        assert!(ellipse_in_frame(&side, &flat).is_err());
    }

    #[test]
    fn a_point_is_read_along_the_axis_to_a_plane_and_moved_onto_a_cylinder() {
        let k = kernel();
        // The tube's end at z = 4 and the plate's halfway plane z = 2: 2 back along +z.
        let half = plane(v(30.0, -30.0, 2.0), v(0.0, 0.0, 1.0));
        let d = along_axis_to_plane(&k, &half, v(10.0, 0.0, 4.0), v(0.0, 0.0, 5.0)).unwrap();
        assert!(d.is_some_and(|d| (d + 2.0).abs() < 1e-12), "{d:?}");
        // An axis along the plane never reaches it.
        let none = along_axis_to_plane(&k, &half, v(10.0, 0.0, 4.0), v(1.0, 0.0, 0.0)).unwrap();
        assert_eq!(none, None);
        // (6, 8, 4) is 10 from the z axis: on radius 9 it is (5.4, 7.2, 4).
        let p = onto_cylinder(v(0.0, 0.0, -7.0), v(0.0, 0.0, 2.0), 9.0, v(6.0, 8.0, 4.0)).unwrap();
        assert!((p - v(5.4, 7.2, 4.0)).length() < 1e-12, "{p:?}");
        assert!(onto_cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 9.0, v(0.0, 0.0, 4.0)).is_err());
        assert!(onto_cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), -1.0, v(1.0, 0.0, 4.0)).is_err());
    }

    #[test]
    fn a_plane_tilted_within_the_angular_tolerance_still_meets_a_cylinder_in_its_exact_ellipse() {
        // Under a 5 degree angular tolerance. The plane through the origin with normal
        // (20, 0, 1) / √401 is tilted about 2.9 degrees off the z axis: not along it, so no lines
        // (a line along the plane at that tilt leaves the cylinder). The radius-1 cylinder about
        // z meets it in the ellipse of semi-axes 1 and 1 / cos = √401.
        let mut k = kernel();
        k.tolerances.ang_tol_deg = 5.0;
        let rib = plane(v(0.0, 0.0, 0.0), v(20.0, 0.0, 1.0));
        let Some(PlaneCylinder::Ellipse {
            ellipse, square, ..
        }) = plane_meets_cylinder(&k, &rib, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1.0).unwrap()
        else {
            panic!("no ellipse");
        };
        assert!(!square);
        assert!((ellipse.minor.length() - 1.0).abs() < 1e-12, "{ellipse:?}");
        assert!(
            (ellipse.major.length() - 401f64.sqrt()).abs() < 401f64.sqrt() * 1e-12,
            "{ellipse:?}"
        );
        let n = rib.outward.unitize().unwrap();
        for p in [
            ellipse.centre + ellipse.major,
            ellipse.centre - ellipse.major,
            ellipse.centre + ellipse.minor,
            ellipse.centre - ellipse.minor,
        ] {
            assert!((off_z(p) - 1.0).abs() < 1e-12, "{p:?}");
            assert!(p.distance_along(rib.point, n).abs() < 1e-12, "{p:?}");
        }
        // A cut 1 in 20 off square to a radius-10 cylinder, within the angular tolerance too, is
        // the ellipse of semi-axes 10 and 10 √401 / 20, no circle of 10.
        let skew = plane(v(0.0, 0.0, 2.0), v(0.0, 1.0, 20.0));
        let Some(PlaneCylinder::Ellipse {
            ellipse, square, ..
        }) = plane_meets_cylinder(&k, &skew, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 10.0).unwrap()
        else {
            panic!("no ellipse");
        };
        assert!(!square);
        assert!((ellipse.minor.length() - 10.0).abs() < 1e-12, "{ellipse:?}");
        assert!(
            (ellipse.major.length() - 401f64.sqrt() / 2.0).abs() < 1e-12,
            "{ellipse:?}"
        );
        // 1 in 10^6 off square (tan θ = 10^-6): r·tan θ = 9e-6 for radius 9, within the zone
        // tolerance 1e-5: a circle, and tilted.
        let nearly = plane(v(0.0, 0.0, 2.0), v(0.0, 1e-6, 1.0));
        let met = plane_meets_cylinder(&k, &nearly, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 9.0);
        assert!(
            matches!(
                met.unwrap(),
                Some(PlaneCylinder::Ellipse {
                    square: true,
                    tilted: true,
                    ..
                })
            ),
            "nearly square"
        );
    }

    #[test]
    fn a_slight_tilt_is_no_circle_when_the_rim_leaves_the_plane() {
        // A radius-9 halfway cylinder about z and a plane of slope 1 in 10^4 (normal (0, 10^-4,
        // 1)): the semi-axes 9 and 9 √(1 + 10^-8) differ by about 4.5e-8, within the zone
        // tolerance 1e-5, but the end of the round sheet (the circle of 9 square to z) leaves the
        // plane by up to 9 · 10^-4 along z: no circle.
        let k = kernel();
        let slope = plane(v(0.0, 0.0, 2.0), v(0.0, 1e-4, 1.0));
        let Some(PlaneCylinder::Ellipse {
            ellipse,
            square,
            tilted,
        }) = plane_meets_cylinder(&k, &slope, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 9.0).unwrap()
        else {
            panic!("no ellipse");
        };
        assert!(!square && tilted, "{ellipse:?}");
        assert!(ellipse.major.length() - 9.0 < 1e-7, "{ellipse:?}");
        // A radius-1 bore tilted 1 in 4096: its semi-axes 1 and √(1 + 2^-24) differ by about
        // 3e-8, but it is tilted (its two mouths through a 4 mm plate lie 4/4096 apart), and
        // r·tan θ = 1/4096 is past the zone tolerance.
        let bore = plane(v(0.0, 0.0, 2.0), v(0.0, 1.0, 4096.0));
        let met = plane_meets_cylinder(&k, &bore, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1.0);
        assert!(
            matches!(
                met.unwrap(),
                Some(PlaneCylinder::Ellipse {
                    square: false,
                    tilted: true,
                    ..
                })
            ),
            "slight bore"
        );
    }

    #[test]
    fn a_square_cut_of_a_huge_radius_is_square() {
        // r = 1e155 (r² overflows): the plane z = 2 square to the z axis meets it in the circle of
        // r, square and not tilted; its semi-axes are r long each.
        let k = kernel();
        let floor = plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0));
        let Some(PlaneCylinder::Ellipse {
            ellipse,
            square,
            tilted,
        }) = plane_meets_cylinder(&k, &floor, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1e155).unwrap()
        else {
            panic!("no circle");
        };
        assert!(square && !tilted, "{ellipse:?}");
        assert!(finite(ellipse.major) && finite(ellipse.minor));
        assert_eq!(ellipse.centre, v(0.0, 0.0, 2.0));
        // Slanted 1 in 20 at that radius: r·tan θ = 5e153, no circle.
        let skew = plane(v(0.0, 0.0, 2.0), v(0.0, 1.0, 20.0));
        let met = plane_meets_cylinder(&k, &skew, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1e155);
        assert!(matches!(
            met.unwrap(),
            Some(PlaneCylinder::Ellipse {
                square: false,
                tilted: true,
                ..
            })
        ));
    }

    #[test]
    fn an_ellipse_its_quarters_cannot_place_is_refused() {
        // A unit circle about (2^54, 0, 0), read in a frame at the origin: 2^54 ± 1 rounds to
        // 2^54 (the spacing there is 4), so every end of its quarters would have x = 2^54.
        // Refused. In a frame centred on it, it is the unit circle's quarters.
        let far = det::powi(2.0_f64, 54);
        let circle = Ellipse3 {
            centre: v(far, 0.0, 0.0),
            major: v(1.0, 0.0, 0.0),
            minor: v(0.0, 1.0, 0.0),
        };
        let frame = |x: f64| Frame {
            origin: v(x, 0.0, 0.0),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, 1.0, 0.0),
        };
        assert!(ellipse_in_frame(&frame(0.0), &circle).is_err());
        let quarters = ellipse_in_frame(&frame(far), &circle).unwrap();
        assert_eq!(quarters[0].a, [1.0, 0.0]);
        assert_eq!(quarters[0].apex, [1.0, 1.0]);
        assert_eq!(quarters[0].b, [0.0, 1.0]);
        assert_eq!(quarters[2].a, [-1.0, 0.0]);
    }

    #[test]
    fn a_huge_radius_gives_finite_lines_along_the_axis() {
        // r = 1e155 (r² overflows): the plane x = 0 through the z axis cuts it in the lines
        // through (0, ±1e155, 0) along z.
        let k = kernel();
        let rib = plane(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0));
        let Some(PlaneCylinder::Lines(lines)) =
            plane_meets_cylinder(&k, &rib, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1e155).unwrap()
        else {
            panic!("no lines");
        };
        let mut ys: Vec<f64> = lines.iter().map(|l| l.point.y).collect();
        ys.sort_by(f64::total_cmp);
        assert_eq!(ys, vec![-1e155, 1e155], "{lines:?}");
        assert!(lines.iter().all(|l| finite(l.point) && l.point.x == 0.0));
        // Radius 9 still gives the lines through (0, ±9).
        let Some(PlaneCylinder::Lines(lines)) =
            plane_meets_cylinder(&k, &rib, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 9.0).unwrap()
        else {
            panic!("no lines");
        };
        let mut ys: Vec<f64> = lines.iter().map(|l| l.point.y).collect();
        ys.sort_by(f64::total_cmp);
        assert_eq!(ys, vec![-9.0, 9.0], "{lines:?}");
    }

    #[test]
    fn an_ellipse_far_from_the_origin_reads_as_the_same_quarters() {
        // A unit circle about a frame origin at (2^53, 0, 0) (where 2^53 + 1 rounds to 2^53)
        // reads as the same four quarters as the unit circle about the origin.
        let far = det::powi(2.0_f64, 53);
        let at = |x: f64| {
            let frame = Frame {
                origin: v(x, 0.0, 0.0),
                x: v(1.0, 0.0, 0.0),
                y: v(0.0, 1.0, 0.0),
            };
            let circle = Ellipse3 {
                centre: v(x, 0.0, 0.0),
                major: v(1.0, 0.0, 0.0),
                minor: v(0.0, 1.0, 0.0),
            };
            ellipse_in_frame(&frame, &circle).unwrap()
        };
        let (near_origin, far_off) = (at(0.0), at(far));
        assert_eq!(near_origin, far_off);
        assert_eq!(far_off[0].a, [1.0, 0.0]);
        assert_eq!(far_off[0].b, [0.0, 1.0]);
        assert_eq!(far_off[0].apex, [1.0, 1.0]);
    }

    #[test]
    fn a_distance_along_the_axis_too_large_to_represent_is_refused() {
        // From z = -1e308 to the plane z = 1e308 along z: 2e308, past the largest float.
        let k = kernel();
        let high = plane(v(0.0, 0.0, 1e308), v(0.0, 0.0, 1.0));
        let low = v(0.0, 0.0, -1e308);
        assert!(along_axis_to_plane(&k, &high, low, v(0.0, 0.0, 1.0)).is_err());
        // An axis along the plane is still None, and a finite crossing Some.
        assert_eq!(
            along_axis_to_plane(&k, &high, low, v(1.0, 0.0, 0.0)).unwrap(),
            None
        );
        assert_eq!(
            along_axis_to_plane(&k, &high, v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0)).unwrap(),
            Some(1e308)
        );
    }

    #[test]
    fn an_ellipse_whose_centre_would_miss_the_plane_is_refused() {
        // The plane z = 1 square to the z axis, the axis given through (0, 0, -1e16): the travel
        // 1e16 + 1 rounds to 1e16 and the centre would land at z = 0, 1 off the plane, with every
        // number finite. Refused. The same axis given through the origin, or 1e6 below it, puts
        // the centre at (0, 0, 1) exactly, square.
        let k = kernel();
        let floor = plane(v(0.0, 0.0, 1.0), v(0.0, 0.0, 1.0));
        let far = plane_meets_cylinder(&k, &floor, v(0.0, 0.0, -1e16), v(0.0, 0.0, 1.0), 9.0);
        assert!(
            matches!(far, Err(SolidError::InvalidInput { .. })),
            "{far:?}"
        );
        for z in [0.0, -1e6] {
            let Some(PlaneCylinder::Ellipse {
                ellipse,
                square,
                tilted,
            }) = plane_meets_cylinder(&k, &floor, v(0.0, 0.0, z), v(0.0, 0.0, 1.0), 9.0).unwrap()
            else {
                panic!("no ellipse from z = {z}");
            };
            assert_eq!(ellipse.centre, v(0.0, 0.0, 1.0));
            assert!(square && !tilted);
        }
    }

    #[test]
    fn a_tilted_circle_is_bounded_whole_not_at_points_on_it() {
        // The unit circle about the origin in the frame x = (2, 1, 2) / 3, y = (-2, 2, 1) / 3
        // (unit, at right angles; normal m = x × y = (-1, -2, 2) / 3), against the plane z = 0:
        // a point at angle t lies (2 cos t + sin t) / 3 from it, at most √(4 + 1) / 3 = √5 / 3
        // (= √(1 − (n · m)²) with n · m = 2 / 3), at t = atan(1 / 2), 26.6 degrees: between the
        // points at 0 and 45 degrees, which lie 2 / 3 and √2 / 2 from it. Eight points a quarter
        // of a right angle apart (nine along the edge, its ends one point) all lie within 0.72 of
        // the plane; the circle does not.
        let floor = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let (x, y) = (
            v(2.0, 1.0, 2.0) * (1.0 / 3.0),
            v(-2.0, 2.0, 1.0) * (1.0 / 3.0),
        );
        let off = circle_off_plane(&floor, v(0.0, 0.0, 0.0), x, y, 1.0).unwrap();
        let expected = 5f64.sqrt() / 3.0;
        assert!((off - expected).abs() < 1e-15, "{off} against {expected}");
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let at = [
            (1.0, 0.0),
            (h, h),
            (0.0, 1.0),
            (-h, h),
            (-1.0, 0.0),
            (-h, -h),
            (0.0, -1.0),
            (h, -h),
        ];
        let sampled = at
            .iter()
            .map(|(c, s)| (x * *c + y * *s).z.abs())
            .fold(0.0, f64::max);
        assert!((sampled - h).abs() < 1e-15, "{sampled}");
        let tol = 0.72;
        assert!(sampled <= tol && off > tol, "{sampled} {off}");
        assert!(!circle_on_plane(&floor, v(0.0, 0.0, 0.0), x, y, 1.0, tol).unwrap());
        assert!(circle_on_plane(&floor, v(0.0, 0.0, 0.0), x, y, 1.0, 0.75).unwrap());
        // The centre 0.01 off the plane adds 0.01; radius 9 scales the tilt's part.
        let off = circle_off_plane(&floor, v(5.0, -3.0, 0.01), x, y, 9.0).unwrap();
        let expected = 0.01 + 3.0 * 5f64.sqrt();
        assert!((off - expected).abs() < 1e-13, "{off} against {expected}");
    }

    #[test]
    fn a_circle_in_the_plane_is_zero_off_it_and_bad_input_is_refused() {
        // Radius 9 about (3, 4, 2) square to z, against z = 2 (either way out): 0 exactly.
        for out in [1.0, -1.0] {
            let half = plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, out));
            let (x, y) = (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
            assert_eq!(
                circle_off_plane(&half, v(3.0, 4.0, 2.0), x, y, 9.0).unwrap(),
                0.0
            );
            assert!(circle_on_plane(&half, v(3.0, 4.0, 2.0), x, y, 9.0, 0.0).unwrap());
        }
        let half = plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0));
        let (x, y) = (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
        for r in [f64::NAN, f64::INFINITY, -1.0] {
            assert!(
                circle_off_plane(&half, v(0.0, 0.0, 2.0), x, y, r).is_err(),
                "{r}"
            );
        }
        assert!(circle_off_plane(&half, v(0.0, 0.0, 2.0), x, x, 1.0).is_err());
        assert!(circle_off_plane(
            &plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 0.0)),
            v(0.0, 0.0, 2.0),
            x,
            y,
            1.0
        )
        .is_err());
        assert!(circle_on_plane(&half, v(0.0, 0.0, 2.0), x, y, 1.0, f64::NAN).is_err());
        assert!(circle_on_plane(&half, v(0.0, 0.0, 2.0), x, y, 1.0, -1.0).is_err());
    }

    #[test]
    fn a_point_is_moved_onto_a_cylinder_whatever_point_of_the_axis_is_given() {
        // The z axis through (0, 0, 0) and through (0, 0, -1e16) (where 1e16 + 1 rounds to
        // 1e16): (6, 8, 1) is 10 from it, and on radius 9 is (5.4, 7.2, 1) either way.
        for z in [0.0, -1e16] {
            let p = onto_cylinder(v(0.0, 0.0, z), v(0.0, 0.0, 1.0), 9.0, v(6.0, 8.0, 1.0)).unwrap();
            assert!((p - v(5.4, 7.2, 1.0)).length() < 1e-12, "{z}: {p:?}");
            assert_eq!(p.z, 1.0, "{z}: {p:?}");
        }
    }

    /// A tube of radii 8 and 10 on a plate, joined on its halfway radius 9 about (3, -4).
    fn tube_circle() -> JointCircle {
        JointCircle {
            centre: Point2::new(3.0, -4.0),
            radius: 9.0,
            inner: 8.0,
            outer: 10.0,
        }
    }

    #[test]
    fn a_tubes_joint_bands_are_exact_circles_of_the_walls_radii() {
        use std::f64::consts::PI;
        let b = circle_joint_bands(&tube_circle()).unwrap();
        let area = |r: &Region2| regions_area(std::slice::from_ref(r)).unwrap();
        let close = |x: f64, y: f64| (x - y).abs() <= y * 1e-12;
        // Discs of 10, 9 and 8: 100 pi, 81 pi, 64 pi. The rim 8..9: 17 pi. Outside the wall,
        // 10..12: 44 pi. Inside the bore, 6..8: 28 pi.
        assert!(close(area(&b.outer_disc), 100.0 * PI), "{b:?}");
        assert!(close(area(&b.joint_disc), 81.0 * PI), "{b:?}");
        assert!(close(area(&b.inner_disc), 64.0 * PI), "{b:?}");
        assert!(close(area(&b.rim), 17.0 * PI), "{b:?}");
        // The wall's foot, 8..10: 36 pi.
        assert!(close(area(&b.foot), 36.0 * PI), "{b:?}");
        assert!(close(area(&b.outside), 44.0 * PI), "{b:?}");
        assert!(close(area(&b.inside), 28.0 * PI), "{b:?}");
        // Each a single full arc about the centre; holes clockwise.
        let Seg2::Arc { center, sweep, .. } = b.outside.holes[0].segs[0] else {
            panic!("{b:?}")
        };
        assert_eq!((center.x, center.y, sweep), (3.0, -4.0, -TAU));
        // A bore narrower than the wall is thick: its whole disc is the band inside it.
        let narrow = JointCircle {
            centre: Point2::new(0.0, 0.0),
            radius: 2.0,
            inner: 1.0,
            outer: 3.0,
        };
        let b = circle_joint_bands(&narrow).unwrap();
        assert!(
            b.inside.holes.is_empty() && close(area(&b.inside), PI),
            "{b:?}"
        );
    }

    #[test]
    fn nonsense_joint_circles_are_refused() {
        let c = tube_circle();
        for bad in [
            JointCircle {
                radius: f64::NAN,
                ..c
            },
            JointCircle {
                centre: Point2::new(f64::INFINITY, 0.0),
                ..c
            },
            JointCircle { inner: 0.0, ..c },
            JointCircle { radius: 11.0, ..c },
            JointCircle {
                inner: 10.0,
                radius: 10.0,
                ..c
            },
            JointCircle {
                outer: 1e308,
                radius: 1e308,
                ..c
            },
        ] {
            assert!(circle_joint_bands(&bad).is_err(), "{bad:?}");
        }
        let b = circle_joint_bands(&c).unwrap();
        assert!(band_coverage(&[], &b.outside, f64::NAN).is_err());
        assert!(area_left(&[], -1.0).is_err());
    }

    #[test]
    fn a_band_is_covered_whole_in_part_or_not_at_all() {
        let c = tube_circle();
        let b = circle_joint_bands(&c).unwrap();
        // All of the ring outside the wall; half its width (10..11); nothing; a sliver of area
        // 1e-14 against a tolerance of 1e-6 (1e-12 of area) is nothing.
        assert_eq!(
            band_coverage(std::slice::from_ref(&b.outside), &b.outside, 1e-6).unwrap(),
            Coverage::Whole
        );
        let half = circle_joint_bands(&JointCircle {
            inner: 9.0,
            radius: 9.5,
            ..c
        })
        .unwrap();
        // The ring 10..11 (the band outside a wall of radii 9 and 10).
        assert_eq!(
            band_coverage(std::slice::from_ref(&half.outside), &b.outside, 1e-6).unwrap(),
            Coverage::Part
        );
        assert_eq!(
            band_coverage(&[], &b.outside, 1e-6).unwrap(),
            Coverage::Clear
        );
        let sliver = Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Line {
                        a: Point2::new(0.0, 0.0),
                        b: Point2::new(1e-7, 0.0),
                    },
                    Seg2::Line {
                        a: Point2::new(1e-7, 0.0),
                        b: Point2::new(1e-7, 1e-7),
                    },
                    Seg2::Line {
                        a: Point2::new(1e-7, 1e-7),
                        b: Point2::new(0.0, 0.0),
                    },
                ],
            },
            holes: Vec::new(),
        };
        assert_eq!(
            band_coverage(std::slice::from_ref(&sliver), &b.outside, 1e-6).unwrap(),
            Coverage::Clear
        );
        // What is left filled over: the disc of 10 counts, the sliver does not.
        let left = area_left(std::slice::from_ref(&b.outer_disc), 1e-6).unwrap();
        assert!(
            (left - 100.0 * std::f64::consts::PI).abs() < 1e-10,
            "{left}"
        );
        assert_eq!(area_left(std::slice::from_ref(&sliver), 1e-6).unwrap(), 0.0);
    }

    #[test]
    fn a_band_is_whole_only_within_tol_times_its_perimeter() {
        // The ring 10..12 outside the tube's wall, perimeter 2 pi (10 + 12) = 44 pi, at tol 1e-6:
        // the allowance is 44 pi 1e-6 (about 1.382e-4). Covered to 12 - d, the sheet misses
        // pi (144 - (12 - d)²) = pi d (24 - d). d = 1.7e-6 misses about 1.282e-4, under it:
        // whole. d = 2e-6 misses about 1.508e-4, 9 % over it: part. The old rule (a millionth of
        // the band's 44 pi) allowed the same 1.382e-4 whatever tol was; at tol 1e-7 the
        // allowance is a tenth of it and d = 2e-7 is part too.
        let c = tube_circle();
        let b = circle_joint_bands(&c).unwrap();
        let short = |d: f64| Region2 {
            outer: circle_loop(c.centre, 12.0 - d),
            holes: vec![circle_loop(c.centre, 10.0).reversed()],
        };
        assert_eq!(
            band_coverage(std::slice::from_ref(&b.outside), &b.outside, 1e-6).unwrap(),
            Coverage::Whole
        );
        assert_eq!(
            band_coverage(&[short(1.7e-6)], &b.outside, 1e-6).unwrap(),
            Coverage::Whole
        );
        assert_eq!(
            band_coverage(&[short(2e-6)], &b.outside, 1e-6).unwrap(),
            Coverage::Part
        );
        assert_eq!(
            band_coverage(&[short(1.7e-7)], &b.outside, 1e-7).unwrap(),
            Coverage::Whole
        );
        assert_eq!(
            band_coverage(&[short(2e-7)], &b.outside, 1e-7).unwrap(),
            Coverage::Part
        );
    }

    /// A rectangle's four corners in order.
    fn quad(a: Point3, b: Point3, c: Point3, d: Point3) -> Vec<Point3> {
        vec![a, b, c, d]
    }

    /// The joint lines of `sheets` (each with its halfway plane) where each of `meetings` (two
    /// sheet indices each) meets, the line from the two sheets' planes.
    fn lines_of(sheets: &[(Vec<Point3>, OutwardPlane)], meetings: &[[usize; 2]]) -> Vec<JointLine> {
        let k = kernel();
        let on: Vec<SheetOnPlane> = sheets
            .iter()
            .map(|(c, p)| SheetOnPlane {
                corners: c,
                plane: *p,
            })
            .collect();
        let m: Vec<Meeting> = meetings
            .iter()
            .map(|[a, b]| Meeting {
                line: planes_meeting(&k, &sheets[*a].1, &sheets[*b].1)
                    .unwrap()
                    .unwrap(),
                sheets: vec![*a, *b],
            })
            .collect();
        joint_lines(&k, &on, &m).unwrap()
    }

    /// Whether the line's ends are `p` and `q`, either way round.
    fn ends_are(j: &JointLine, p: Point3, q: Point3) -> bool {
        let [a, b] = j.ends;
        let at = |x: Point3, y: Point3| (x - y).length() < 1e-9;
        (at(a, p) && at(b, q)) || (at(a, q) && at(b, p))
    }

    #[test]
    fn two_sheets_ending_on_one_line_are_a_corner_from_end_to_end() {
        // A floor sheet at z = 1 and a wall sheet at x = 1, each with an edge on x = 1, z = 1
        // from y = 1 to 40 (as an L's joint leaves them): one corner, those ends.
        let floor = (
            quad(
                v(1.0, 1.0, 1.0),
                v(40.0, 1.0, 1.0),
                v(40.0, 40.0, 1.0),
                v(1.0, 40.0, 1.0),
            ),
            plane(v(0.0, 0.0, 1.0), v(0.0, 0.0, -1.0)),
        );
        let wall = (
            quad(
                v(1.0, 1.0, 1.0),
                v(1.0, 40.0, 1.0),
                v(1.0, 40.0, 30.0),
                v(1.0, 1.0, 30.0),
            ),
            plane(v(1.0, 0.0, 0.0), v(-1.0, 0.0, 0.0)),
        );
        let got = lines_of(&[floor, wall], &[[0, 1]]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Corner, vec![0, 1])
        );
        assert!(
            ends_are(&got[0], v(1.0, 1.0, 1.0), v(1.0, 40.0, 1.0)),
            "{got:?}"
        );
    }

    #[test]
    fn crossing_ribs_on_a_split_floor_are_two_tees_and_a_cross() {
        // The sheets two ribs crossing on a floor leave: the floor's four quarters at z = 2 and
        // the ribs' halves, all reaching the lines x = 0, y = 0 and z = 2 (from x, y = -50 to 50;
        // the ribs up to z = 24). Each quarter meets the rib halves beside it, and each rib half
        // the two across.
        let floor = plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, -1.0));
        let (along_x, along_y) = (
            plane(v(0.0, 0.0, 0.0), v(0.0, -1.0, 0.0)),
            plane(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)),
        );
        let sq = |x0: f64, y0: f64| {
            quad(
                v(x0, y0, 2.0),
                v(x0 + 50.0, y0, 2.0),
                v(x0 + 50.0, y0 + 50.0, 2.0),
                v(x0, y0 + 50.0, 2.0),
            )
        };
        let rib_x = |x0: f64| {
            quad(
                v(x0, 0.0, 2.0),
                v(x0 + 50.0, 0.0, 2.0),
                v(x0 + 50.0, 0.0, 24.0),
                v(x0, 0.0, 24.0),
            )
        };
        let rib_y = |y0: f64| {
            quad(
                v(0.0, y0, 2.0),
                v(0.0, y0 + 50.0, 2.0),
                v(0.0, y0 + 50.0, 24.0),
                v(0.0, y0, 24.0),
            )
        };
        let sheets = [
            (sq(-50.0, 0.0), floor),
            (sq(0.0, 0.0), floor),
            (sq(-50.0, -50.0), floor),
            (sq(0.0, -50.0), floor),
            (rib_x(-50.0), along_x),
            (rib_x(0.0), along_x),
            (rib_y(0.0), along_y),
            (rib_y(-50.0), along_y),
        ];
        let meetings = [
            [0, 4],
            [2, 4],
            [1, 5],
            [3, 5],
            [0, 6],
            [1, 6],
            [2, 7],
            [3, 7],
            [4, 6],
            [4, 7],
            [5, 6],
            [5, 7],
        ];
        let got = lines_of(&sheets, &meetings);
        assert_eq!(got.len(), 3, "{got:?}");
        let find = |p: Point3, q: Point3| {
            got.iter()
                .find(|j| ends_are(j, p, q))
                .unwrap_or_else(|| panic!("{got:?}"))
        };
        let tee_x = find(v(-50.0, 0.0, 2.0), v(50.0, 0.0, 2.0));
        assert_eq!(
            (tee_x.meet, tee_x.sheets.clone()),
            (WallsMeet::Tee, vec![0, 1, 2, 3, 4, 5])
        );
        let tee_y = find(v(0.0, -50.0, 2.0), v(0.0, 50.0, 2.0));
        assert_eq!(
            (tee_y.meet, tee_y.sheets.clone()),
            (WallsMeet::Tee, vec![0, 1, 2, 3, 6, 7])
        );
        let cross = find(v(0.0, 0.0, 2.0), v(0.0, 0.0, 24.0));
        assert_eq!(
            (cross.meet, cross.sheets.clone()),
            (WallsMeet::Cross, vec![4, 5, 6, 7])
        );
    }

    #[test]
    fn a_line_across_a_sheet_runs_on_past_both_sides_and_a_sheet_out_of_reach_is_no_joint() {
        // A whole floor at z = 2 and a rib from x = -20 to 20 carried down onto it: the line
        // y = 0, z = 2 runs across the floor's interior, so the floor runs on past it on both
        // sides: a T, from the rib's one end to its other.
        let floor = (
            quad(
                v(-50.0, -50.0, 2.0),
                v(50.0, -50.0, 2.0),
                v(50.0, 50.0, 2.0),
                v(-50.0, 50.0, 2.0),
            ),
            plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0)),
        );
        let rib = (
            quad(
                v(-20.0, 0.0, 2.0),
                v(20.0, 0.0, 2.0),
                v(20.0, 0.0, 24.0),
                v(-20.0, 0.0, 24.0),
            ),
            plane(v(0.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
        );
        let got = lines_of(&[floor.clone(), rib], &[[0, 1]]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Tee, vec![0, 1])
        );
        assert!(
            ends_are(&got[0], v(-20.0, 0.0, 2.0), v(20.0, 0.0, 2.0)),
            "{got:?}"
        );
        // The rib's sheet stopping at z = 4, short of the floor's plane, and the floor with no
        // edge on the line: no sheet's edge lies on it, so there is no joint.
        let short = (
            quad(
                v(-20.0, 0.0, 4.0),
                v(20.0, 0.0, 4.0),
                v(20.0, 0.0, 24.0),
                v(-20.0, 0.0, 24.0),
            ),
            plane(v(0.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
        );
        assert!(lines_of(&[floor.clone(), short.clone()], &[[0, 1]]).is_empty());
        // The floor's two halves moved onto the line from either side, the rib short of it:
        // one wall on the line, no joint.
        let half = |y0: f64, y1: f64| {
            (
                quad(
                    v(-50.0, y0, 2.0),
                    v(50.0, y0, 2.0),
                    v(50.0, y1, 2.0),
                    v(-50.0, y1, 2.0),
                ),
                floor.1,
            )
        };
        assert!(lines_of(
            &[half(-50.0, 0.0), half(0.0, 50.0), short],
            &[[0, 2], [1, 2]]
        )
        .is_empty());
    }

    /// A floor half at z = 2 from y = `y0` to `y1`, x -50 to 50.
    fn floor_half(y0: f64, y1: f64) -> (Vec<Point3>, OutwardPlane) {
        (
            quad(
                v(-50.0, y0, 2.0),
                v(50.0, y0, 2.0),
                v(50.0, y1, 2.0),
                v(-50.0, y1, 2.0),
            ),
            plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0)),
        )
    }

    /// A rib sheet in the plane y = 0 from x = `x0` to `x1` and z = `z0` to `z1`.
    fn rib_on_y0(x0: f64, x1: f64, z0: f64, z1: f64) -> (Vec<Point3>, OutwardPlane) {
        (
            quad(
                v(x0, 0.0, z0),
                v(x1, 0.0, z0),
                v(x1, 0.0, z1),
                v(x0, 0.0, z1),
            ),
            plane(v(0.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
        )
    }

    #[test]
    fn a_joint_line_is_only_as_long_as_two_walls_share_it() {
        // A floor split on y = 0 (its halves' edges on y = 0, z = 2 from x = -50 to 50) and a rib
        // from x = -20 to 20 standing on that line: the floor alone lies on it past the rib's
        // ends, so the T is the rib's 40, (-20, 0, 2) to (20, 0, 2), as for the floor unsplit.
        let got = lines_of(
            &[
                floor_half(-50.0, 0.0),
                floor_half(0.0, 50.0),
                rib_on_y0(-20.0, 20.0, 2.0, 24.0),
            ],
            &[[0, 2], [1, 2]],
        );
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Tee, vec![0, 1, 2])
        );
        assert!(
            ends_are(&got[0], v(-20.0, 0.0, 2.0), v(20.0, 0.0, 2.0)),
            "{got:?}"
        );
        // A rib under the whole split floor (z = -20 to 2, x = -50 to 50) and a short one above
        // it (x = -20 to 20, z = 2 to 24), both in the plane y = 0: one wall, running on past the
        // line on both sides only from x = -20 to 20. An X there, a T either side of it.
        let got = lines_of(
            &[
                floor_half(-50.0, 0.0),
                floor_half(0.0, 50.0),
                rib_on_y0(-50.0, 50.0, -20.0, 2.0),
                rib_on_y0(-20.0, 20.0, 2.0, 24.0),
            ],
            &[[0, 2], [1, 2], [0, 3], [1, 3]],
        );
        assert_eq!(got.len(), 3, "{got:?}");
        let find = |p: Point3, q: Point3| {
            got.iter()
                .find(|j| ends_are(j, p, q))
                .map_or_else(|| panic!("{got:?}"), |j| (j.meet, j.sheets.clone()))
        };
        assert_eq!(
            find(v(-50.0, 0.0, 2.0), v(-20.0, 0.0, 2.0)),
            (WallsMeet::Tee, vec![0, 1, 2])
        );
        assert_eq!(
            find(v(-20.0, 0.0, 2.0), v(20.0, 0.0, 2.0)),
            (WallsMeet::Cross, vec![0, 1, 2, 3])
        );
        assert_eq!(
            find(v(20.0, 0.0, 2.0), v(50.0, 0.0, 2.0)),
            (WallsMeet::Tee, vec![0, 1, 2])
        );
        // Two walls whose edges on one line only touch end to end (x = 0 to 10 and 10 to 20)
        // share no length of it: no joint.
        let floor = (
            quad(
                v(0.0, 0.0, 2.0),
                v(10.0, 0.0, 2.0),
                v(10.0, 30.0, 2.0),
                v(0.0, 30.0, 2.0),
            ),
            plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0)),
        );
        assert!(lines_of(&[floor, rib_on_y0(10.0, 20.0, 2.0, 24.0)], &[[0, 1]]).is_empty());
    }

    #[test]
    fn a_corner_a_rounding_error_off_the_line_does_not_lose_the_sheets_inside() {
        // An L-shaped floor at z = 0: (0, e), (10, -e), (10, -10), (20, -10), (20, 10), (0, 10),
        // e = 1e-12, within the zone tolerance of y = 0. Its edge from (0, e) to (10, -e) lies on
        // the line y = 0, and the line runs across its interior from x = 10 to 20. A rib in the
        // plane y = 0 from x = 10 to 20 stands there: a T from (10, 0, 0) to (20, 0, 0), the floor
        // running on past it on both sides. The same with e the other way round.
        for e in [1e-12, -1e-12] {
            let floor = (
                vec![
                    v(0.0, e, 0.0),
                    v(10.0, -e, 0.0),
                    v(10.0, -10.0, 0.0),
                    v(20.0, -10.0, 0.0),
                    v(20.0, 10.0, 0.0),
                    v(0.0, 10.0, 0.0),
                ],
                plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0)),
            );
            let got = lines_of(&[floor, rib_on_y0(10.0, 20.0, 0.0, 20.0)], &[[0, 1]]);
            assert_eq!(got.len(), 1, "{e}: {got:?}");
            assert_eq!(
                (got[0].meet, got[0].sheets.clone()),
                (WallsMeet::Tee, vec![0, 1]),
                "{e}"
            );
            assert!(
                ends_are(&got[0], v(10.0, 0.0, 0.0), v(20.0, 0.0, 0.0)),
                "{e}: {got:?}"
            );
        }
    }

    #[test]
    fn nonsense_for_joint_lines_is_refused() {
        let k = kernel();
        let corners = quad(
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
        );
        let p = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let sheet = SheetOnPlane {
            corners: &corners,
            plane: p,
        };
        let line = Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let meet = |sheets: Vec<usize>| Meeting { line, sheets };
        // A meeting naming a sheet past those given, or more sheets than are given.
        assert!(joint_lines(&k, &[sheet], &[meet(vec![0, 1])]).is_err());
        assert!(joint_lines(&k, &[sheet], &[meet(vec![0, 0])]).is_err());
        // More sheets or meetings than MAX_SHEETS.
        let many = vec![sheet; MAX_SHEETS + 1];
        assert!(joint_lines(&k, &many, &[meet(vec![0])]).is_err());
        let meetings = vec![meet(vec![0]); MAX_SHEETS + 1];
        assert!(joint_lines(&k, &[sheet], &meetings).is_err());
        assert!(joint_lines(&k, &many[..MAX_SHEETS], &[meet(vec![0])]).is_ok());
        // Two corners are no sheet.
        let two = [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)];
        let thin = SheetOnPlane {
            corners: &two,
            plane: p,
        };
        assert!(joint_lines(&k, &[thin], &[meet(vec![0])]).is_err());
        // A corner or a line that is not finite.
        let bad = quad(
            v(f64::NAN, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
        );
        let nan = SheetOnPlane {
            corners: &bad,
            plane: p,
        };
        assert!(joint_lines(&k, &[nan], &[meet(vec![0])]).is_err());
        let far = Meeting {
            line: Line3 {
                point: v(f64::INFINITY, 0.0, 0.0),
                direction: v(1.0, 0.0, 0.0),
            },
            sheets: vec![0],
        };
        assert!(joint_lines(&k, &[sheet], &[far]).is_err());
        // A direction of zero length.
        let still = Meeting {
            line: Line3 {
                point: v(0.0, 0.0, 0.0),
                direction: v(0.0, 0.0, 0.0),
            },
            sheets: vec![0],
        };
        assert!(joint_lines(&k, &[sheet], &[still]).is_err());
        // Nothing given, nothing found.
        assert!(joint_lines(&k, &[], &[]).unwrap().is_empty());
        // A sheet whose plane has a normal of zero length is refused even when no meeting names
        // it; with a good normal and no meeting, nothing is found.
        let flat = SheetOnPlane {
            corners: &corners,
            plane: plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0)),
        };
        assert!(matches!(
            joint_lines(&k, &[flat], &[]),
            Err(SolidError::InvalidInput {
                reason: "a sheet's plane has a normal of zero length",
                ..
            })
        ));
        assert!(joint_lines(&k, &[sheet], &[]).unwrap().is_empty());
        // The counts alone, as a caller checks them before copying: one sheet of 4 corners and a
        // meeting naming it fit; MAX_CORNERS + 1 corners, two corners, or a meeting naming two
        // sheets of one do not.
        assert!(joint_lines_counts([4].into_iter(), [1].into_iter()).is_ok());
        assert!(joint_lines_counts([MAX_CORNERS].into_iter(), [1].into_iter()).is_ok());
        assert!(joint_lines_counts([MAX_CORNERS + 1].into_iter(), [1].into_iter()).is_err());
        assert!(joint_lines_counts([2].into_iter(), [1].into_iter()).is_err());
        assert!(joint_lines_counts([4].into_iter(), [2].into_iter()).is_err());
        assert!(
            joint_lines_counts(core::iter::repeat_n(4, MAX_SHEETS + 1), core::iter::empty())
                .is_err()
        );
        assert!(
            joint_lines_counts([4].into_iter(), core::iter::repeat_n(1, MAX_SHEETS + 1)).is_err()
        );
    }

    /// A floor at z = 2 (x, y -50 to 50) and a rib in the plane y = 0 from x = 0 to 40 standing on
    /// it (z 2 to 24), the line y = 0, z = 2 their meeting.
    fn floor_and_rib() -> [(Vec<Point3>, OutwardPlane); 2] {
        [
            (
                quad(
                    v(-50.0, -50.0, 2.0),
                    v(50.0, -50.0, 2.0),
                    v(50.0, 50.0, 2.0),
                    v(-50.0, 50.0, 2.0),
                ),
                plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0)),
            ),
            rib_on_y0(0.0, 40.0, 2.0, 24.0),
        ]
    }

    #[test]
    fn two_ribs_a_fraction_of_a_degree_apart_through_one_point_are_two_joints() {
        // The floor and rib of `floor_and_rib`, and a second rib from the origin the other way,
        // along (-200, -1, 0): atan(1 / 200) = 0.29 degrees off the first rib's line, inside the
        // 0.5 degree angular tolerance. Its edge on the floor runs from (0, 0, 2) to
        // (-40, -0.2, 2), 0.2 off the first rib's line at its far end, far outside the zone
        // tolerance, so the two meetings are two lines: a T of the floor and each rib, each from
        // the origin to the rib's far end.
        let [floor, rib] = floor_and_rib();
        let other = (
            quad(
                v(0.0, 0.0, 2.0),
                v(-40.0, -0.2, 2.0),
                v(-40.0, -0.2, 24.0),
                v(0.0, 0.0, 24.0),
            ),
            plane(v(0.0, 0.0, 0.0), v(1.0, -200.0, 0.0)),
        );
        let got = lines_of(&[floor, rib, other], &[[0, 1], [0, 2]]);
        assert_eq!(got.len(), 2, "{got:?}");
        let find = |p: Point3, q: Point3| {
            got.iter()
                .find(|j| ends_are(j, p, q))
                .map_or_else(|| panic!("{got:?}"), |j| (j.meet, j.sheets.clone()))
        };
        assert_eq!(
            find(v(0.0, 0.0, 2.0), v(40.0, 0.0, 2.0)),
            (WallsMeet::Tee, vec![0, 1])
        );
        assert_eq!(
            find(v(0.0, 0.0, 2.0), v(-40.0, -0.2, 2.0)),
            (WallsMeet::Tee, vec![0, 2])
        );
    }

    #[test]
    fn joint_lines_stops_when_cancelled_and_reads_the_same_when_not() {
        // The floor and rib of `floor_and_rib`: one meeting, one line, cuts at x = -50, 0, 40 and
        // 50. A token cancelled before the call stops it; one cancelled from its seventh poll (the
        // call, its two sheets and its meeting checked, the meeting, the line, then the first
        // stretch of it) stops it in the loop over the line's stretches; one that only counts
        // gives the T from (0, 0, 2) to (40, 0, 2).
        let sheets = floor_and_rib();
        let on: Vec<SheetOnPlane> = sheets
            .iter()
            .map(|(c, p)| SheetOnPlane {
                corners: c,
                plane: *p,
            })
            .collect();
        let read = |token: CancelToken| {
            let mut k = kernel();
            let line = planes_meeting(&k, &sheets[0].1, &sheets[1].1)
                .unwrap()
                .unwrap();
            k.set_cancel_token(token);
            joint_lines(
                &k,
                &on,
                &[Meeting {
                    line,
                    sheets: vec![0, 1],
                }],
            )
        };
        let now = CancelToken::new();
        now.cancel();
        assert!(matches!(read(now), Err(SolidError::Cancelled { .. })));
        assert!(matches!(
            read(CancelToken::after_polls(7)),
            Err(SolidError::Cancelled { .. })
        ));
        let got = read(CancelToken::after_polls(u64::MAX)).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Tee, vec![0, 1])
        );
        assert!(
            ends_are(&got[0], v(0.0, 0.0, 2.0), v(40.0, 0.0, 2.0)),
            "{got:?}"
        );
    }

    /// `sheets` (each with its halfway plane) read by `kernel` with `meetings`, each a line and
    /// the sheets on it.
    fn read_with(
        k: &Kernel,
        sheets: &[(Vec<Point3>, OutwardPlane)],
        meetings: &[(Line3, Vec<usize>)],
    ) -> Result<Vec<JointLine>> {
        let on: Vec<SheetOnPlane> = sheets
            .iter()
            .map(|(c, p)| SheetOnPlane {
                corners: c,
                plane: *p,
            })
            .collect();
        let m: Vec<Meeting> = meetings
            .iter()
            .map(|(line, sheets)| Meeting {
                line: *line,
                sheets: sheets.clone(),
            })
            .collect();
        joint_lines(k, &on, &m)
    }

    #[test]
    fn a_normal_or_direction_too_long_to_square_keeps_its_direction() {
        // (0, 0, 1e200) is finite, but its square overflows: made unit through its squared
        // length it is (0, 0, 0). Scaled by its largest coordinate first it is (0, 0, 1): square
        // to a wall at x = 0, and the floor of `floor_and_rib` with that normal, read along the
        // line with a direction of (1e200, 0, 0), is the same T from (0, 0, 2) to (40, 0, 2).
        let k = kernel();
        let up = v(0.0, 0.0, 1e200);
        let wall = plane(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0));
        let got = planes_angle(&k, &plane(v(0.0, 0.0, 2.0), up), &wall).unwrap();
        assert!(
            got.square && (got.angle - crate::math::PI * 0.5).abs() < 1e-12,
            "{got:?}"
        );
        let [floor, rib] = floor_and_rib();
        let line = planes_meeting(&k, &floor.1, &rib.1).unwrap().unwrap();
        let huge = (floor.0.clone(), plane(floor.1.point, up));
        let long = Line3 {
            point: line.point,
            direction: line.direction * 1e200,
        };
        for (sheets, line) in [
            ([floor.clone(), rib.clone()], line),
            ([huge, rib.clone()], long),
        ] {
            let got = read_with(&k, &sheets, &[(line, vec![0, 1])]).unwrap();
            assert_eq!(got.len(), 1, "{got:?}");
            assert_eq!(
                (got[0].meet, got[0].sheets.clone()),
                (WallsMeet::Tee, vec![0, 1])
            );
            assert!(
                ends_are(&got[0], v(0.0, 0.0, 2.0), v(40.0, 0.0, 2.0)),
                "{got:?}"
            );
        }
    }

    #[test]
    fn a_floor_far_from_the_origin_reads_as_at_the_origin() {
        // A floor 1 x 1 at z = 0 and a wall at y = 0 standing on its edge there, from x = 0 to 1:
        // an L from (0, 0, 0) to (1, 0, 0). Moved by (2^30, 2^30, 0), the floor's corners' cross
        // products about the origin are about 2^60 and their sum, twice its area, rounds to 0;
        // about its first corner the floor keeps its area, and the L is the same one moved.
        let k = kernel();
        let at = |o: Point3| {
            let floor = (
                quad(
                    o,
                    o + v(1.0, 0.0, 0.0),
                    o + v(1.0, 1.0, 0.0),
                    o + v(0.0, 1.0, 0.0),
                ),
                plane(o, v(0.0, 0.0, 1.0)),
            );
            let wall = (
                quad(
                    o,
                    o + v(1.0, 0.0, 0.0),
                    o + v(1.0, 0.0, 1.0),
                    o + v(0.0, 0.0, 1.0),
                ),
                plane(o, v(0.0, -1.0, 0.0)),
            );
            let line = planes_meeting(&k, &floor.1, &wall.1).unwrap().unwrap();
            read_with(&k, &[floor, wall], &[(line, vec![0, 1])]).unwrap()
        };
        let far = v(1_073_741_824.0, 1_073_741_824.0, 0.0);
        for o in [v(0.0, 0.0, 0.0), far] {
            let got = at(o);
            assert_eq!(got.len(), 1, "{o:?}: {got:?}");
            assert_eq!(
                (got[0].meet, got[0].sheets.clone()),
                (WallsMeet::Corner, vec![0, 1])
            );
            assert!(ends_are(&got[0], o, o + v(1.0, 0.0, 0.0)), "{o:?}: {got:?}");
        }
    }

    #[test]
    fn two_corners_on_one_line_are_one_only_when_their_walls_match_one_to_one() {
        // Two L stretches side by side on the x axis, each two walls through the axis turned
        // about it: from x = 0 to 10 at 0 and 0.8 degrees (each wall ending on the axis, the one
        // at 0.8 the other way), from x = 10 to 20 at 0.4 and 90 degrees. Within the 0.5 degree
        // angular tolerance the 0.4 degree wall holds both the 0 and the 0.8 degree ones, but
        // nothing holds the 90 degree wall: two corners, not one. The two walls of each stretch
        // turned together instead (0 and 90, 0.4 and 90.4 degrees: each matches one) are one.
        // cos and sin of 0.4 degrees 0.9999756307053947, 0.0069812602979615525; of 0.8 degrees
        // 0.9999025240093042, 0.013962180339145272.
        let (c4, s4) = (0.999_975_630_705_394_7, 0.006_981_260_297_961_552_5);
        let (c8, s8) = (0.999_902_524_009_304_2, 0.013_962_180_339_145_272);
        // A wall from x = `x0` to `x1` reaching 10 from the axis along (0, `y`, `z`).
        let wall = |x0: f64, x1: f64, y: f64, z: f64| {
            (
                quad(
                    v(x0, 0.0, 0.0),
                    v(x1, 0.0, 0.0),
                    v(x1, 10.0 * y, 10.0 * z),
                    v(x0, 10.0 * y, 10.0 * z),
                ),
                plane(v(0.0, 0.0, 0.0), v(0.0, -z, y)),
            )
        };
        let axis = Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let k = kernel();
        let apart = [
            wall(0.0, 10.0, 1.0, 0.0),
            wall(0.0, 10.0, -c8, -s8),
            wall(10.0, 20.0, c4, s4),
            wall(10.0, 20.0, 0.0, 1.0),
        ];
        let got = read_with(&k, &apart, &[(axis, vec![0, 1]), (axis, vec![2, 3])]).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.iter().all(|j| j.meet == WallsMeet::Corner), "{got:?}");
        assert_eq!(
            (got[0].sheets.clone(), got[1].sheets.clone()),
            (vec![0, 1], vec![2, 3])
        );
        assert!(
            ends_are(&got[0], v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)),
            "{got:?}"
        );
        assert!(
            ends_are(&got[1], v(10.0, 0.0, 0.0), v(20.0, 0.0, 0.0)),
            "{got:?}"
        );
        let together = [
            wall(0.0, 10.0, 1.0, 0.0),
            wall(0.0, 10.0, 0.0, 1.0),
            wall(10.0, 20.0, c4, s4),
            wall(10.0, 20.0, -s4, c4),
        ];
        let got = read_with(&k, &together, &[(axis, vec![0, 1]), (axis, vec![2, 3])]).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Corner, vec![0, 1, 2, 3])
        );
        assert!(
            ends_are(&got[0], v(0.0, 0.0, 0.0), v(20.0, 0.0, 0.0)),
            "{got:?}"
        );
    }

    #[test]
    fn an_edge_longer_than_the_tolerance_is_not_lost_where_cuts_are_merged() {
        // A zone tolerance of 1. On the x axis: a floor at z = 0 with its edge from x = 0 to 10
        // (on the side y > 0), a second floor in that plane with its edge from 2 to 10 (y < 0),
        // and a rib at y = 0 standing on the axis from x = 1 to 2.5. The cuts 0, 1, 2, 2.5 and 10
        // merge into 0, 2 and 10. The rib's 1.5 is more than the tolerance: with its ends moved to
        // the cuts they were merged into (0 and 2) it is on [0, 2], with the first floor alone
        // there, an L from (0, 0, 0) to (2, 0, 0). Read with its own ends it covered the middle of
        // neither stretch and the joint was lost.
        let mut k = kernel();
        k.tolerances.zone_tol_3d = 1.0;
        let floor = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let sheets = [
            (
                quad(
                    v(0.0, 0.0, 0.0),
                    v(10.0, 0.0, 0.0),
                    v(10.0, 10.0, 0.0),
                    v(0.0, 10.0, 0.0),
                ),
                floor,
            ),
            (
                quad(
                    v(2.0, 0.0, 0.0),
                    v(2.0, -10.0, 0.0),
                    v(10.0, -10.0, 0.0),
                    v(10.0, 0.0, 0.0),
                ),
                floor,
            ),
            rib_on_y0(1.0, 2.5, 0.0, 10.0),
        ];
        let axis = Line3 {
            point: v(0.0, 0.0, 0.0),
            direction: v(1.0, 0.0, 0.0),
        };
        let got = read_with(&k, &sheets, &[(axis, vec![0, 2]), (axis, vec![1, 2])]).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Corner, vec![0, 2])
        );
        assert!(
            ends_are(&got[0], v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0)),
            "{got:?}"
        );
    }

    #[test]
    fn a_cancelled_read_stops_before_it_checks_the_sheets() {
        // One good sheet and no meeting: nothing to find, but a token cancelled before the call
        // stops it before the sheets are checked; uncancelled, nothing is found.
        let corners = quad(
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
        );
        let sheets = [(corners, plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0)))];
        let mut k = kernel();
        let now = CancelToken::new();
        now.cancel();
        k.set_cancel_token(now);
        assert!(matches!(
            read_with(&k, &sheets, &[]),
            Err(SolidError::Cancelled { .. })
        ));
        assert!(read_with(&kernel(), &sheets, &[]).unwrap().is_empty());
    }

    #[test]
    fn the_angle_between_planes_is_read_up_to_a_right_angle_and_square_within_tolerance() {
        let k = kernel();
        let floor = plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0));
        // Square: a wall's plane x = 0, whichever way it faces.
        for n in [v(1.0, 0.0, 0.0), v(-3.0, 0.0, 0.0)] {
            let got = planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), n)).unwrap();
            assert!(
                got.square && (got.angle - crate::math::PI * 0.5).abs() < 1e-12,
                "{got:?}"
            );
        }
        // The normal (0, 3, 4) / 5 is cos = 0.8 from the floor's: acos 0.8 = 0.6435011087932844,
        // whichever way either faces; not square.
        for n in [v(0.0, 3.0, 4.0), v(0.0, -3.0, -4.0)] {
            let got = planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), n)).unwrap();
            assert!(
                !got.square && (got.angle - 0.643_501_108_793_284_4).abs() < 1e-12,
                "{got:?}"
            );
        }
        // Parallel: 0. Within the angular tolerance (0.5 degrees) of square: square.
        let got = planes_angle(&k, &floor, &plane(v(0.0, 0.0, 9.0), v(0.0, 0.0, -1.0))).unwrap();
        assert!(!got.square && got.angle.abs() < 1e-12, "{got:?}");
        // (1, 0, 0.005) is atan(1 / 0.005) = pi / 2 - atan(0.005) = 1.5657963684609383 from the
        // floor's normal: 0.29 degrees off square, square.
        let nearly =
            planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.005))).unwrap();
        assert!(
            nearly.square && (nearly.angle - 1.565_796_368_460_938_3).abs() < 1e-12,
            "{nearly:?}"
        );
        // Square means |cos| <= sin 0.5 degrees = 0.0087265: (1, 0, 0.0085) has cos 0.0084997
        // (just inside), (1, 0, 0.0090) cos 0.0089996 (just outside).
        let inside =
            planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0085))).unwrap();
        assert!(inside.square, "{inside:?}");
        let outside =
            planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0090))).unwrap();
        assert!(!outside.square, "{outside:?}");
        // Parallel to precision: the floor and a plane facing the other way (angle 0), and one
        // whose normal is off by rounding. A slight kink, 0.3 degrees (inside the angular
        // tolerance, so the planes meet in no joint line), is not parallel.
        assert!(
            got.parallel && !inside.parallel && !nearly.parallel,
            "{got:?}"
        );
        let rounding =
            planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(1e-15, -1e-15, 1.0))).unwrap();
        assert!(rounding.parallel, "{rounding:?}");
        let kink =
            planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(0.005_236, 0.0, 1.0))).unwrap();
        assert!(!kink.parallel && !kink.square, "{kink:?}");
        // Nonsense is refused.
        assert!(planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0))).is_err());
        assert!(planes_angle(&k, &floor, &plane(v(0.0, 0.0, 0.0), v(f64::NAN, 0.0, 1.0))).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
