
    use super::*;

    #[test]
    fn a_floor_and_a_wall_ending_on_one_line_are_a_corner_through_ops() {
        // An L's two sheets as its joint leaves them: the floor at z = 1 and the wall at x = 1,
        // each with an edge on x = 1, z = 1 from y = 1 to 40. One corner, those ends; the planes
        // square to each other.
        let floor = OutwardPlane {
            point: [0.0, 0.0, 1.0],
            outward: [0.0, 0.0, -1.0],
        };
        let wall = OutwardPlane {
            point: [1.0, 0.0, 0.0],
            outward: [-1.0, 0.0, 0.0],
        };
        let sheets = [
            SheetOnPlane {
                corners: vec![
                    [1.0, 1.0, 1.0],
                    [40.0, 1.0, 1.0],
                    [40.0, 40.0, 1.0],
                    [1.0, 40.0, 1.0],
                ],
                plane: floor,
            },
            SheetOnPlane {
                corners: vec![
                    [1.0, 1.0, 1.0],
                    [1.0, 40.0, 1.0],
                    [1.0, 40.0, 30.0],
                    [1.0, 1.0, 30.0],
                ],
                plane: wall,
            },
        ];
        let line = planes_meeting(&floor, &wall).unwrap().unwrap();
        let got = joint_lines(
            &sheets,
            &[Meeting {
                line,
                sheets: vec![0, 1],
            }],
        )
        .unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].meet, got[0].sheets.clone()),
            (WallsMeet::Corner, vec![0, 1])
        );
        let [a, b] = got[0].ends;
        let mut ys = [a[1], b[1]];
        ys.sort_by(f64::total_cmp);
        assert!(
            (ys[0] - 1.0).abs() < 1e-12 && (ys[1] - 40.0).abs() < 1e-12,
            "{got:?}"
        );
        assert!(
            [a, b]
                .iter()
                .all(|p| (p[0] - 1.0).abs() < 1e-12 && (p[2] - 1.0).abs() < 1e-12),
            "{got:?}"
        );
        let angle = planes_angle(&floor, &wall).unwrap();
        assert!(angle.square, "{angle:?}");
        // A meeting naming a sheet past those given, or a normal of zero length, is the
        // kernel's refusal: `Error::Refused`, as documented.
        assert!(matches!(
            joint_lines(
                &sheets,
                &[Meeting {
                    line,
                    sheets: vec![2]
                }]
            ),
            Err(crate::Error::Refused { .. })
        ));
        let zero = OutwardPlane {
            point: [0.0, 0.0, 0.0],
            outward: [0.0, 0.0, 0.0],
        };
        assert!(matches!(
            planes_angle(&floor, &zero),
            Err(crate::Error::Refused { .. })
        ));
        // Too many corners (MAX_CORNERS + 1) or too many meetings (MAX_SHEETS + 1) are the
        // kernel's refusal, read from the counts before anything is copied.
        let big = SheetOnPlane {
            corners: vec![[1.0, 1.0, 1.0]; solidcore::surface::mid_joint::MAX_CORNERS + 1],
            plane: floor,
        };
        assert!(joint_lines(&[big], &[]).is_err());
        let many = vec![
            Meeting {
                line,
                sheets: vec![0],
            };
            solidcore::surface::mid_joint::MAX_SHEETS + 1
        ];
        assert!(joint_lines(&sheets, &many).is_err());
        // A wall leaning so its normal is (3, 0, 4) / 5 from the floor's: not square.
        let lean = OutwardPlane {
            point: [0.0, 0.0, 0.0],
            outward: [3.0, 0.0, 4.0],
        };
        assert!(!planes_angle(&floor, &lean).unwrap().square);
    }

    #[test]
    fn a_tubes_halfway_cylinder_meets_a_plates_halfway_plane_in_a_circle_through_ops() {
        let half = OutwardPlane {
            point: [0.0, 0.0, 2.0],
            outward: [0.0, 0.0, 1.0],
        };
        let met = plane_meets_cylinder(&half, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 9.0).unwrap();
        let Some(PlaneCylinder::Ellipse {
            ellipse,
            square,
            tilted,
        }) = met
        else {
            panic!("{met:?}");
        };
        assert!(square && !tilted);
        assert_eq!(ellipse.centre, [0.0, 0.0, 2.0]);
        let frame = Frame {
            origin: [0.0, 0.0, 2.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
        };
        let quarters = ellipse_in_frame(&frame, &ellipse).unwrap();
        for q in &quarters {
            // 9 from the centre: 81 squared.
            assert!((q.a[0] * q.a[0] + q.a[1] * q.a[1] - 81.0).abs() < 1e-10);
        }
        let d = along_axis_to_plane(&half, [10.0, 0.0, 4.0], [0.0, 0.0, 1.0]).unwrap();
        assert!(d.is_some_and(|d| (d + 2.0).abs() < 1e-12));
        let p = onto_cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 9.0, [10.0, 0.0, 4.0]).unwrap();
        assert!((p[0] - 9.0).abs() < 1e-12 && p[1].abs() < 1e-12 && (p[2] - 4.0).abs() < 1e-12);
        assert!(onto_cylinder([0.0; 3], [0.0, 0.0, 1.0], 9.0, [0.0, 0.0, 4.0]).is_err());
        let rib = OutwardPlane {
            point: [0.0, 0.0, 0.0],
            outward: [1.0, 0.0, 0.0],
        };
        let met = plane_meets_cylinder(&rib, [0.0; 3], [0.0, 0.0, 1.0], 9.0).unwrap();
        assert!(matches!(met, Some(PlaneCylinder::Lines(l)) if l.len() == 2));
        // A radius-1 bore tilted 1 in 4096: tilted, and no circle (r·tan θ = 1/4096).
        let bore = OutwardPlane {
            point: [0.0, 0.0, 2.0],
            outward: [0.0, 1.0, 4096.0],
        };
        let met = plane_meets_cylinder(&bore, [0.0; 3], [0.0, 0.0, 1.0], 1.0).unwrap();
        assert!(matches!(
            met,
            Some(PlaneCylinder::Ellipse {
                square: false,
                tilted: true,
                ..
            })
        ));
    }

    /// A clockwise circle of `r` about `c`: a hole.
    fn hole(c: Vec2, r: f64) -> solidcore_record::Loop2 {
        solidcore_record::Loop2 {
            segs: vec![solidcore_record::Seg2::Arc {
                center: c,
                radius: r,
                start: 0.0,
                sweep: -std::f64::consts::TAU,
            }],
        }
    }

    fn square(half: f64, holes: Vec<solidcore_record::Loop2>) -> Region2 {
        Region2 {
            outer: solidcore_record::Loop2::polygon(&[
                Vec2::new(-half, -half),
                Vec2::new(half, -half),
                Vec2::new(half, half),
                Vec2::new(-half, half),
            ]),
            holes,
        }
    }

    fn area(regions: &[Region2]) -> f64 {
        regions
            .iter()
            .map(|r| crate::prism::region_area(r).unwrap().value)
            .sum()
    }

    /// A tube of radii 8 and 10 about `c`, joined on its halfway radius 9.
    fn tube(c: Vec2) -> JointCircle {
        JointCircle {
            centre: c,
            radius: 9.0,
            inner: 8.0,
            outer: 10.0,
        }
    }

    #[test]
    fn a_plates_sheet_is_ended_on_the_circle_of_the_tube_it_carries() {
        use std::f64::consts::PI;
        // A plate's sheet 60 x 60 with the bore's hole (radius 8): 3600 - 64 pi, filled over the
        // tube's foot (radii 8 to 10, 36 pi). Joined on radius 9: 3600 - 81 pi, one hole, the
        // foot the joint's.
        let o = Vec2::new(0.0, 0.0);
        let foot = Region2 {
            outer: solidcore_record::Loop2::circle(o, 10.0),
            holes: vec![hole(o, 8.0)],
        };
        let plate = square(30.0, vec![hole(o, 8.0)]);
        let made = join_on_circles(&[plate], &[foot], 36.0 * PI, &[tube(o)], 1e-6).unwrap();
        assert_eq!(
            (made.joined.as_slice(), made.partial.as_slice()),
            (&[0][..], &[][..])
        );
        assert_eq!(made.shared.len(), 1, "{made:?}");
        assert_eq!(made.shared[0].holes.len(), 1, "{made:?}");
        let a = area(&made.shared);
        assert!((a - (3600.0 - 81.0 * PI)).abs() < 1e-9, "{a}");
        assert_eq!(made.filled_over, 0.0, "{made:?}");
    }

    #[test]
    fn a_cups_floor_reaches_out_to_the_circle_and_keeps_its_own_holes() {
        use std::f64::consts::PI;
        // A cup's floor sheet: radius 18 (the bore), a hole of radius 2 at (8, 0). Its wall of
        // radii 18 and 20 is joined on 19: the floor gains the rim 18..19, its hole stays open:
        // 361 pi - 4 pi = 357 pi.
        let o = Vec2::new(0.0, 0.0);
        let floor = Region2 {
            outer: solidcore_record::Loop2::circle(o, 18.0),
            holes: vec![hole(Vec2::new(8.0, 0.0), 2.0)],
        };
        let wall = JointCircle {
            centre: o,
            radius: 19.0,
            inner: 18.0,
            outer: 20.0,
        };
        let made = join_on_circles(&[floor], &[], 0.0, &[wall], 1e-6).unwrap();
        assert_eq!(made.joined, vec![0], "{made:?}");
        let a = area(&made.shared);
        assert!((a - 357.0 * PI).abs() < 1e-9, "{a}");
        assert_eq!(made.shared[0].holes.len(), 1, "{made:?}");
    }

    #[test]
    fn joining_one_cups_floor_keeps_the_other_floor_and_joins_it_too() {
        use std::f64::consts::PI;
        // Two floors of radius 18, about (0, 0) and (100, 0), each in a wall of radii 18 and 20
        // joined on 19. Joining the first must not drop the second: both are kept and both
        // joined, each reaching out to 19: 2 x 361 pi.
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0));
        let floor = |c: Vec2| Region2 {
            outer: solidcore_record::Loop2::circle(c, 18.0),
            holes: vec![],
        };
        let wall = |c: Vec2| JointCircle {
            centre: c,
            radius: 19.0,
            inner: 18.0,
            outer: 20.0,
        };
        let made =
            join_on_circles(&[floor(a), floor(b)], &[], 0.0, &[wall(a), wall(b)], 1e-6).unwrap();
        assert_eq!(
            (made.joined.as_slice(), made.partial.as_slice()),
            (&[0, 1][..], &[][..]),
            "{made:?}"
        );
        assert_eq!(made.shared.len(), 2, "{made:?}");
        for r in &made.shared {
            let one = area(std::slice::from_ref(r));
            assert!((one - 361.0 * PI).abs() < 1e-9, "{one}");
        }
    }

    #[test]
    fn a_tube_at_a_plates_edge_is_partial_and_the_sheet_keeps_its_edge() {
        use std::f64::consts::PI;
        // The tube at (19, 0): the ring a wall thickness outside it (10 to 12) runs past the
        // plate's edge x = 30. Not joined: partial, the sheet as it was (3600 - 64 pi), and the
        // filled-over area as given. A circle the sheet does not touch at all (at (100, 0)) is
        // neither joined nor partial.
        let c = Vec2::new(19.0, 0.0);
        let plate = square(30.0, vec![hole(c, 8.0)]);
        let made = join_on_circles(
            &[plate],
            &[],
            5.0,
            &[tube(c), tube(Vec2::new(100.0, 0.0))],
            1e-6,
        )
        .unwrap();
        assert_eq!((made.joined.len(), made.partial.as_slice()), (0, &[0][..]));
        let a = area(&made.shared);
        assert!((a - (3600.0 - 64.0 * PI)).abs() < 1e-9, "{a}");
        assert_eq!(made.filled_over, 5.0);
        // Radii out of order are the kernel's refusal.
        let bad = JointCircle {
            inner: 12.0,
            ..tube(c)
        };
        assert!(join_on_circles(&[square(30.0, vec![])], &[], 0.0, &[bad], 1e-6).is_err());
    }

    #[test]
    fn an_l_brackets_leg_is_extended_to_the_joint_line_through_ops() {
        let joint = planes_meeting(
            &OutwardPlane {
                point: [0.0, 1.0, 0.0],
                outward: [0.0, 1.0, 0.0],
            },
            &OutwardPlane {
                point: [1.0, 0.0, 0.0],
                outward: [1.0, 0.0, 0.0],
            },
        )
        .unwrap()
        .unwrap();
        let leg = [
            [2.0, 1.0, 0.0],
            [40.0, 1.0, 0.0],
            [40.0, 1.0, 20.0],
            [2.0, 1.0, 20.0],
        ];
        let EdgeMove::Moved(moved) = move_edge_onto_line(&leg, 3, &joint).unwrap() else {
            panic!("not moved");
        };
        let near = |p: &[f64; 3], x: f64, z: f64| {
            (p[0] - x).abs() < 1e-12 && (p[1] - 1.0).abs() < 1e-12 && (p[2] - z).abs() < 1e-12
        };
        assert!(moved.iter().any(|p| near(p, 1.0, 0.0)), "{moved:?}");
        assert!(moved.iter().any(|p| near(p, 1.0, 20.0)), "{moved:?}");
        assert_eq!(moved.len(), 4);
    }

    #[test]
    fn parallel_planes_have_no_joint_and_nonsense_is_refused() {
        let floor = OutwardPlane {
            point: [0.0, 0.0, 0.0],
            outward: [0.0, 0.0, 1.0],
        };
        let roof = OutwardPlane {
            point: [0.0, 0.0, 3.0],
            outward: [0.0, 0.0, -1.0],
        };
        assert_eq!(planes_meeting(&floor, &roof).unwrap(), None);
        let line = Line {
            point: [f64::NAN, 0.0, 0.0],
            direction: [0.0, 1.0, 0.0],
        };
        let sheet = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        assert!(move_edge_onto_line(&sheet, 0, &line).is_err());
    }

    #[test]
    fn a_side_on_its_line_or_one_that_would_fold_is_said_through_ops() {
        // The 4 x 2 sheet's left side (corner 3 to 0, x = 0): on the line x = 0 already, not on
        // x = 5; moved to x = 5 it would turn the top side (corner 2 to 3) round past x = 4.
        let sheet = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        let at = |x: f64| Line {
            point: [x, 0.0, 0.0],
            direction: [0.0, 1.0, 0.0],
        };
        assert_eq!(sides_on_line(&sheet, &at(0.0)).unwrap(), vec![3]);
        assert!(sides_on_line(&sheet, &at(5.0)).unwrap().is_empty());
        assert!(matches!(
            sides_on_line(&sheet[..2], &at(0.0)),
            Err(crate::Error::Refused { .. })
        ));
        assert_eq!(
            move_edge_onto_line(&sheet, 3, &at(5.0)).unwrap(),
            EdgeMove::Folds { side: 2 }
        );
        let closed = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        assert_eq!(
            move_edge_onto_line(&closed, 1, &at(5.0)).unwrap(),
            EdgeMove::Collapsed { side: 1 }
        );
    }

    #[test]
    fn the_sides_along_an_edge_or_a_line_are_read_through_ops() {
        let sheet = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        // The bottom side lies within an edge from x = -1 to 5, either way round; the top side
        // (corner 2 to 3) on the line y = 2.
        let edge = Along::Segment([[5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]]);
        assert_eq!(sides_along(&sheet, &edge, 1e-9).unwrap(), vec![0]);
        let top = Along::Line(Line {
            point: [9.0, 2.0, 0.0],
            direction: [1.0, 0.0, 0.0],
        });
        assert_eq!(sides_along(&sheet, &top, 1e-9).unwrap(), vec![2]);
        let point = Along::Segment([[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
        assert!(sides_along(&sheet, &point, 1e-9).unwrap().is_empty());
        // Refused, as the docs say: a two-corner polygon, a negative slack.
        assert!(matches!(
            sides_along(&sheet[..2], &edge, 1e-9),
            Err(crate::Error::Refused { .. })
        ));
        assert!(matches!(
            sides_along(&sheet, &edge, -1.0),
            Err(crate::Error::Refused { .. })
        ));
        // Too many corners: refused on the count, before the corners are copied, by all three.
        let crowd = vec![[0.0, 0.0, 0.0]; solidcore::surface::mid_joint::MAX_CORNERS + 1];
        let line = Line {
            point: [0.0, 0.0, 0.0],
            direction: [1.0, 0.0, 0.0],
        };
        assert!(matches!(
            sides_along(&crowd, &edge, 1e-9),
            Err(crate::Error::Refused { .. })
        ));
        assert!(matches!(
            sides_on_line(&crowd, &line),
            Err(crate::Error::Refused { .. })
        ));
        assert!(matches!(
            move_edge_onto_line(&crowd, 0, &line),
            Err(crate::Error::Refused { .. })
        ));
    }

    /// A record holding only edges: circles of radius 1 about the origin in frame (`x`, `y`), each
    /// with `uses` uses.
    fn circle_edges(edges: &[([f64; 3], [f64; 3], usize)]) -> Brep {
        use solidcore_record::brep::{Edge, EdgeUseRef, Frame as RecordFrame};
        let edge = |(x_axis, y_axis, uses): ([f64; 3], [f64; 3], usize)| Edge {
            curve: Curve::Circle {
                frame: RecordFrame {
                    origin: [0.0, 0.0, 0.0],
                    x_axis,
                    y_axis,
                },
                radius: 1.0,
            },
            nurbs: None,
            interval: [0.0, 6.0],
            vertices: [0, 0],
            tolerance: 1e-7,
            uses: vec![
                EdgeUseRef {
                    face: 0,
                    r#loop: 0,
                    position: 0,
                    upper: false,
                };
                uses
            ],
        };
        Brep {
            version: 1,
            tolerance: 1e-7,
            regions: Vec::new(),
            shells: Vec::new(),
            faces: Vec::new(),
            edges: edges.iter().copied().map(edge).collect(),
            vertices: Vec::new(),
        }
    }

    #[test]
    fn a_sheets_rim_is_checked_whole_against_the_plane_through_ops() {
        // Against z = 0. A circle square to z: 0 off, on the plane at any tolerance. The frame
        // x = (2, 1, 2) / 3, y = (-2, 2, 1) / 3 tilts it: its farthest point lies √5 / 3 =
        // 0.745 off (the kernel's closed form), past 0.72 although its points at every eighth of
        // a turn lie within √2 / 2 = 0.707. An edge of two faces is no rim.
        let floor = OutwardPlane {
            point: [0.0, 0.0, 0.0],
            outward: [0.0, 0.0, 1.0],
        };
        let square = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let third = 1.0 / 3.0;
        let tilted = (
            [2.0 * third, third, 2.0 * third],
            [-2.0 * third, 2.0 * third, third],
        );
        assert!(rim_on_plane(&circle_edges(&[(square.0, square.1, 1)]), &floor, 0.0).unwrap());
        assert!(!rim_on_plane(&circle_edges(&[(square.0, square.1, 2)]), &floor, 0.0).unwrap());
        let tilted_rim = circle_edges(&[(tilted.0, tilted.1, 1)]);
        assert!(!rim_on_plane(&tilted_rim, &floor, 0.72).unwrap());
        assert!(rim_on_plane(&tilted_rim, &floor, 0.75).unwrap());
        assert!(rim_on_plane(
            &circle_edges(&[(tilted.0, tilted.1, 1), (square.0, square.1, 1)]),
            &floor,
            0.72
        )
        .unwrap());
        assert!(rim_on_plane(&tilted_rim, &floor, f64::NAN).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
