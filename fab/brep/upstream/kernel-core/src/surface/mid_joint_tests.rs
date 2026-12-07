
    use super::*;
    use crate::kernel::KernelOptions;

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
        let a = move_edge_onto_line(&k, &sheet_a, 3, &joint)
            .unwrap()
            .unwrap();
        let b = move_edge_onto_line(&k, &sheet_b, 3, &joint)
            .unwrap()
            .unwrap();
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
        let trimmed = move_edge_onto_line(&k, &sheet, 3, &wall).unwrap().unwrap();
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
        assert_eq!(move_edge_onto_line(&k, &sheet, 3, &across).unwrap(), None);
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
        assert!(move_edge_onto_line(&k, &sheet, 3, &on).unwrap().is_some());
        assert!(move_edge_onto_line(&k, &sheet[..2], 0, &on).is_err());
        let nan = [v(f64::NAN, 0.0, 0.0), sheet[1], sheet[2], sheet[3]];
        assert!(move_edge_onto_line(&k, &nan, 3, &on).is_err());
        let nan_line = Line3 {
            point: v(0.0, f64::INFINITY, 0.0),
            direction: v(0.0, 1.0, 0.0),
        };
        assert!(move_edge_onto_line(&k, &sheet, 3, &nan_line).is_err());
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
