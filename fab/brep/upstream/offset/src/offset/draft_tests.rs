
    use super::*;
    use crate::math::Point2;
    use crate::primitive::api_primitives::{create_box, create_cylinder, create_sphere};
    use crate::query::api_queries::face_bounding_box;
    use crate::surface::procedural_blend::convert::{draft_to_record};
    use crate::topology::brep::p1 as brep_p1;

    const THETA: f64 = 5.0 * core::f64::consts::PI / 180.0;
    /// A draft steep enough to reach past a pocket's floor into the empty pocket behind it.
    const THIRTY: f64 = 30.0 * core::f64::consts::PI / 180.0;

    /// The face of `b` whose tight box is flat at `x = at` (`axis` 0), `y = at` (1) or
    /// `z = at` (2).
    fn flat_face(k: &Kernel, b: &Brep, axis: usize, at: f64) -> FaceId {
        brep_p1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let bx = face_bounding_box(k, b, f, true).unwrap();
                let c = |p: Point3| [p.x, p.y, p.z][axis];
                (c(bx.min()) - at).abs() < 1e-9 && (c(bx.max()) - at).abs() < 1e-9
            })
            .unwrap()
    }

    /// The face of `b` that is no plane.
    fn curved_face(k: &Kernel, b: &Brep) -> FaceId {
        brep_p1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                !matches!(
                    b.face(f)
                        .unwrap()
                        .surface
                        .as_ref()
                        .unwrap()
                        .kind_with_nurb(k)
                        .unwrap(),
                    SurfaceKind::Plane(_)
                )
            })
            .unwrap()
    }

    fn on(k: &Kernel, s: &Surface, a: &Implicit) -> bool {
        lies_on(&as_b_spline(k, s).unwrap().unwrap(), a).unwrap()
    }

    fn up() -> Draft {
        Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, THETA).unwrap()
    }

    /// #29728: two cubic pieces on knots (0 x4, 1 x3, 2 x4), so the joint is point 3, with
    /// spans 1 and 1: `a = b = 1/2`, `N = 1 + 1/4 + 1/4 = 3/2`. The points run along x with
    /// point 4 raised `h` in y, so `e = P3 - (P2 + P4)/2 = (0, -h/2, 0)`. Point 2 moves by
    /// `a e / N = e / 3`, point 3 by `-e / N = -2e/3` and point 4 by `e / 3`, giving y values
    /// `-h/6`, `h/3` and `5h/6`. That makes point 3 the middle of 2 and 4, tangent continuous.
    /// The second column is the first raised 10 in z and moves alike. A raise of 1 (a
    /// corner: it would move 1/3) is past a limit of 1e-6 and stays.
    #[test]
    fn a_drafted_walls_kinked_joint_is_made_tangent_continuous() {
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0];
        let net = |h: f64| -> Vec<Vec<CPoint>> {
            (0..7)
                .map(|i| {
                    let x = f64::from(i);
                    let y = if i == 4 { h } else { 0.0 };
                    vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 10.0, NOW)]
                })
                .collect()
        };
        let h = 3e-7;
        let mut rows = net(h);
        assert!(smooth_joints(&mut rows, &knots, 3, 1e-6));
        for (i, y) in [(2, -h / 6.0), (3, h / 3.0), (4, 5.0 * h / 6.0)] {
            for (c, z) in [(0, 0.0), (1, 10.0)] {
                let p = rows[i][c];
                assert!(
                    (p.y - y).abs() <= 1e-20,
                    "point {i}, column {c}: {} vs {y}",
                    p.y
                );
                assert_eq!((p.x, p.z), (net(h)[i][c].x, z));
            }
        }
        for ((before, at), after) in rows[2].iter().zip(&rows[3]).zip(&rows[4]) {
            let mid = 0.5 * (before.y + after.y);
            assert!((at.y - mid).abs() <= 1e-20);
        }
        // the other points, off the joint, are untouched
        for i in [0, 1, 5, 6] {
            assert_eq!(rows[i], net(h)[i]);
        }

        let mut corner = net(1.0);
        assert!(!smooth_joints(&mut corner, &knots, 3, 1e-6));
        assert_eq!(corner, net(1.0));
    }

    /// #28777 (review): a wall whose section is a circle's arc, kept as a spline. Its offsets are
    /// the turned ones, rational, so the drafted wall is rational too: drafted 5 degrees about
    /// `z = 0`, the quarter cylinder of radius 10 is the cone of radius `10 - z tan 5 degrees`,
    /// and narrows to either side of the neutral plane alike.
    #[test]
    fn a_spline_quarter_cylinder_drafts_to_its_cone() {
        let k = Kernel::default();
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let row = |x: f64, y: f64, w: f64| {
            vec![
                CPoint::new(x * w, y * w, 0.0, w),
                CPoint::new(x * w, y * w, 20.0 * w, w),
            ]
        };
        let net = Nurb::new(
            vec![row(10.0, 0.0, 1.0), row(10.0, 10.0, w), row(0.0, 10.0, 1.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        for swapped in [false, true] {
            let mut net = net.clone();
            if swapped {
                net.swap_uv();
            }
            let source = Surface::from(BSplineSurface::from_nurb(net, false));
            // the net's normal is outward, its transpose's inward
            let wall = drafted_extrusion(&k, &source, !swapped, &up())
                .unwrap()
                .unwrap();
            let definition = DraftDefinition::create(&k, &source, !swapped, up()).unwrap();
            assert!(definition.recertify(&k, &wall).unwrap() <= wall_target(&k));
            let form = as_b_spline(&k, &wall).unwrap().unwrap();
            for i in 0..=8 {
                for j in 0..=4 {
                    let (s, t) = (f64::from(i) / 8.0, f64::from(j) / 4.0);
                    let (u, v) = if swapped { (t, s) } else { (s, t) };
                    let p = form.evaluate_point(Point2::new(u, v)).unwrap();
                    let want = 10.0 - p.z * det::tan(THETA);
                    let got = det::hypot(p.x, p.y);
                    assert!((got - want).abs() <= wall_target(&k), "{got} vs {want}");
                    assert!((p.z - 20.0 * t).abs() <= 1e-12);
                }
            }
        }
    }

    #[test]
    fn hostile_directions_are_refused() {
        for (n, p) in [
            (Vec3::ZERO, Vec3::Z),
            (Vec3::Z, Vec3::new(1e-13, 0.0, 0.0)),
            (Vec3::new(f64::NAN, 0.0, 1.0), Vec3::Z),
        ] {
            assert!(matches!(
                Draft::new(Point3::ZERO, n, p, THETA),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert!(Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, f64::INFINITY).is_err());
        // made unit
        let d = Draft::new(
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::new(0.0, 0.0, 2.0),
            THETA,
        )
        .unwrap();
        assert_eq!((d.neutral_normal(), d.pull()), (Vec3::Z, Vec3::Z));
    }

    /// A box side drafted 5 degrees about the bottom, pulled up: the plane through its line
    /// on the bottom, x = 10 - z tan 5 degrees, a plane kept as its definition at bound 0.
    #[test]
    fn a_side_turns_about_its_line_on_the_neutral_plane() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = flat_face(&k, &b, 0, 10.0);
        let s = draft_surface(&k, &b, f, &up()).unwrap().unwrap();
        assert!(matches!(s.kind(), SurfaceKind::Plane(_)));
        let expected = Implicit::Plane {
            origin: Point3::new(10.0, 0.0, 0.0),
            normal: Vec3::new(det::cos(THETA), 0.0, det::sin(THETA)),
        };
        assert!(on(&k, &s, &expected));
        // (a plane off by a micron is not it)
        assert!(!on(
            &k,
            &s,
            &Implicit::Plane {
                origin: Point3::new(10.001, 0.0, 0.0),
                normal: Vec3::new(det::cos(THETA), 0.0, det::sin(THETA))
            }
        ));
        let blend = s.procedural_blend().unwrap();
        assert!(blend.draft().is_some());
        assert_eq!(blend.bound(), 0.0);
        assert_eq!(blend.recertify(&k).unwrap(), 0.0);
    }

    /// The neutral plane oblique to the pull: the hinge is the line where the face's plane
    /// meets it, x = 10 and 0.6 y + 0.8 z = 0, and the normal turns towards N's part in the
    /// face's plane, (0, 0.6, 0.8): the plane through (10, 0, 0) with normal
    /// (cos t, 0.6 sin t, 0.8 sin t). SolidCraft's hinge (the face's interior point moved along
    /// the pull onto the neutral plane, about n x p) gives the plane
    /// cos t (x - 10) + sin t (z + 0.75 y) = 0 through an interior point at height y: a
    /// different plane for every y.
    #[test]
    fn an_oblique_neutral_plane_hinges_on_its_trace() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = flat_face(&k, &b, 0, 10.0);
        let draft = Draft::new(Point3::ZERO, Vec3::new(0.0, 0.6, 0.8), Vec3::Z, THETA).unwrap();
        let s = draft_surface(&k, &b, f, &draft).unwrap().unwrap();
        // the hinge x = 10, 0.6 y + 0.8 z = 0 makes alpha with the pull, sin alpha = 0.8; the
        // face turns by phi, sin phi = sin t / 0.8, about it, to the normal
        // (cos phi, 0.6 sin phi, 0.8 sin phi): its component along the pull is sin t, so the
        // face is at exactly t to the pull
        let sp = det::sin(THETA) / 0.8;
        let cp = (1.0 - sp * sp).sqrt();
        let drafted = Vec3::new(cp, 0.6 * sp, 0.8 * sp);
        assert!((drafted.dot(Vec3::Z) - det::sin(THETA)).abs() < 1e-15);
        assert!(on(
            &k,
            &s,
            &Implicit::Plane {
                origin: Point3::new(10.0, 0.0, 0.0),
                normal: drafted
            }
        ));
        // turned by t about the hinge instead, the face would be at asin(0.8 sin t), 4 degrees
        let (c, sn) = (det::cos(THETA), det::sin(THETA));
        assert!(!on(
            &k,
            &s,
            &Implicit::Plane {
                origin: Point3::new(10.0, 0.0, 0.0),
                normal: Vec3::new(c, 0.6 * sn, 0.8 * sn)
            }
        ));
        // SolidCraft's: the plane's offset at the origin depends on the interior point
        let old = |y: f64| {
            let inside = Point3::new(10.0, y, 5.0);
            let big_n = draft.neutral_normal();
            let hinge =
                inside + Vec3::Z * ((Point3::ZERO - inside).dot(big_n) / Vec3::Z.dot(big_n));
            let normal = Vec3::new(c, 0.0, sn);
            normal.dot(Point3::ZERO - hinge)
        };
        assert!(
            (old(2.0) - old(8.0)).abs() > 0.1,
            "{} {}",
            old(2.0),
            old(8.0)
        );
    }

    #[test]
    fn a_face_that_is_no_side_is_refused() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let top = flat_face(&k, &b, 2, 10.0);
        assert_eq!(
            draft_surface(&k, &b, top, &up()).unwrap().unwrap_err(),
            DraftRefusal::PlaneAcrossPull
        );
        let side = flat_face(&k, &b, 0, 10.0);
        let flat = Draft::new(Point3::ZERO, Vec3::X, Vec3::Z, THETA).unwrap();
        assert_eq!(
            draft_surface(&k, &b, side, &flat).unwrap().unwrap_err(),
            DraftRefusal::PullInNeutralPlane
        );
        // a side parallel to the neutral plane, the pull a hair off it: no hinge
        let parallel = Draft::new(Point3::ZERO, Vec3::X, Vec3::new(1e-7, 0.0, 1.0), THETA).unwrap();
        assert_eq!(
            draft_surface(&k, &b, side, &parallel).unwrap().unwrap_err(),
            DraftRefusal::PlaneParallelToNeutral
        );
        let ball = create_sphere(&mut k, Point3::ZERO, 5.0).unwrap();
        let f = brep_p1::faces(&ball, None).unwrap()[0];
        assert_eq!(
            draft_surface(&k, &ball, f, &up()).unwrap().unwrap_err(),
            DraftRefusal::NotPlaneOrCone
        );
    }

    /// A pin (the cylinder r 5 about z) drafted 5 degrees about its bottom: the cone of
    /// radius 5 - z tan 5 degrees; a hole (the same surface looked at from its axis) grows,
    /// 5 + z tan 5 degrees.
    #[test]
    fn a_pin_narrows_and_a_hole_widens() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        let f = curved_face(&k, &b);
        let s = draft_surface(&k, &b, f, &up()).unwrap().unwrap();
        assert!(matches!(s.kind(), SurfaceKind::Cone(_)));
        let cone = |t: f64| Implicit::Cone {
            origin: Point3::ZERO,
            axis: Vec3::Z,
            radius: 5.0,
            tan_angle: t,
        };
        assert!(on(&k, &s, &cone(-det::tan(THETA))));
        assert!(!on(&k, &s, &cone(det::tan(THETA))));
        assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
        let SurfaceKind::Cone(c) = b
            .face(f)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .kind_with_nurb(&k)
            .unwrap()
        else {
            panic!()
        };
        let outward = b
            .faceuse(outer_faceuse(&b, f).unwrap().unwrap())
            .unwrap()
            .orientation
            == OrientType::Same;
        let hole = Surface::from(c.drafted_about_plane(&k, !outward, &up()).unwrap().unwrap());
        assert!(on(&k, &hole, &cone(det::tan(THETA))));
    }

    /// Radial drafting preserves the source axis and the angular frame. Re-fitting
    /// the two end circles can perturb that frame and lose exact coaxiality.
    #[test]
    fn a_drafted_cylinder_keeps_its_source_axis() {
        use crate::geom::expansion as exact;
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let b = create_cylinder(&mut k, Point3::ZERO, 10.0, 20.0).unwrap();
        let f = curved_face(&k, &b);
        let SurfaceKind::Cone(source) = b.face(f).unwrap().surface.as_ref().unwrap().kind() else {
            panic!("cylinder")
        };
        let frame = source.canonical().origin;
        for pull in [Vec3::Z, -Vec3::Z] {
            for degrees in [3.0_f64, 5.0] {
                let draft = Draft::new(
                    Point3::new(0.0, 0.0, 10.0),
                    Vec3::Z,
                    pull,
                    degrees.to_radians(),
                )
                .unwrap();
                let s = draft_surface(&k, &b, f, &draft).unwrap().unwrap();
                let SurfaceKind::Cone(cone) = s.kind() else {
                    panic!("drafted cone")
                };
                let placement = cone.canonical().origin;
                assert_eq!(placement.x_axis(), frame.x_axis());
                assert_eq!(placement.y_axis(), frame.y_axis());
                let axis = frame.x_axis().cross(frame.y_axis());
                let was = exact::cross(frame.origin(), axis).unwrap();
                let now = exact::cross(placement.origin(), axis).unwrap();
                for (a, c) in was.iter().zip(&now) {
                    assert!(
                        exact::is_zero(&exact::sub(a, c)),
                        "pull={pull:?}, angle={degrees}: {placement:?} vs {frame:?}"
                    );
                }
                assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
            }
        }
    }

    /// A frustum r 10 at its base to 8 at its top, 20 tall, drafted 5 degrees about its base:
    /// its generators turn 5 degrees more, radius 10 + z tan(atan(-0.1) - 5 degrees).
    #[test]
    fn a_cone_about_the_pull_turns_its_generators() {
        let mut k = Kernel::default();
        let b =
            crate::primitive::api_primitives::create_cone(&mut k, Point3::ZERO, 10.0, 8.0, 20.0)
                .unwrap();
        let f = curved_face(&k, &b);
        let s = draft_surface(&k, &b, f, &up()).unwrap().unwrap();
        let t = det::tan(det::atan(-0.1_f64) - THETA);
        assert!(on(
            &k,
            &s,
            &Implicit::Cone {
                origin: Point3::ZERO,
                axis: Vec3::Z,
                radius: 10.0,
                tan_angle: t
            }
        ));
        assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
        // Cancelling the source slope gives a zero-angle cone on the same axis;
        // its analytic label must agree with the cylinder-shaped edited net.
        let SurfaceKind::Cone(source) = b.face(f).unwrap().surface.as_ref().unwrap().kind() else {
            panic!("cone")
        };
        let cancel = Draft::new(
            Point3::ZERO,
            Vec3::Z,
            Vec3::Z,
            det::atan(source.tan_semi_angle()),
        )
        .unwrap();
        let straight = draft_surface(&k, &b, f, &cancel).unwrap().unwrap();
        assert!(on(
            &k,
            &straight,
            &Implicit::Cone {
                origin: Point3::ZERO,
                axis: Vec3::Z,
                radius: 10.0,
                tan_angle: 0.0,
            }
        ));
        assert_eq!(
            straight.procedural_blend().unwrap().recertify(&k).unwrap(),
            0.0
        );
    }

    /// A cone of radius 10 at z = 0 and 5 at z = 10 has its apex at z = 20: about the planes
    /// z = 25 and z = 21 its radius is -2.5 and -0.5, so neither has a hinge circle. The
    /// refusal says so, apart from a cone that closes within the face's span. The plane
    /// through the apex itself is left out: there the radius is 0 only up to rounding, and
    /// its sign differs between platforms.
    #[test]
    fn a_cone_about_a_plane_at_or_past_its_apex_is_refused_as_such() {
        let mut k = Kernel::default();
        let b =
            crate::primitive::api_primitives::create_cone(&mut k, Point3::ZERO, 10.0, 5.0, 10.0)
                .unwrap();
        let f = curved_face(&k, &b);
        for height in [25.0, 21.0] {
            let past = Draft::new(Point3::new(0.0, 0.0, height), Vec3::Z, Vec3::Z, THETA).unwrap();
            assert_eq!(
                draft_surface(&k, &b, f, &past).unwrap().unwrap_err(),
                DraftRefusal::NeutralPlanePastApex
            );
        }
        let below = Draft::new(Point3::new(0.0, 0.0, 15.0), Vec3::Z, Vec3::Z, THETA).unwrap();
        assert!(draft_surface(&k, &b, f, &below).unwrap().is_ok());
    }

    /// #22807: an R 10, height 100 cylinder drafted 6 degrees about its base closes to a point at
    /// z = 10 / tan(6 deg) ~ 95.14 < 100, so it is refused as `DraftRefusal::ConeCloses`; 5 degrees
    /// stays open past the top (apex at ~114.3) and succeeds.
    #[test]
    fn a_cylinder_that_closes_before_its_top_is_refused_as_cone_closes() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 10.0, 100.0).unwrap();
        let f = curved_face(&k, &b);
        let steep = Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, 6.0_f64.to_radians()).unwrap();
        assert_eq!(
            draft_surface(&k, &b, f, &steep).unwrap().unwrap_err(),
            DraftRefusal::ConeCloses
        );
        let open = Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, 5.0_f64.to_radians()).unwrap();
        assert!(draft_surface(&k, &b, f, &open).unwrap().is_ok());
    }

    #[test]
    fn a_cylinder_off_the_pull_is_refused() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        let f = curved_face(&k, &b);
        let sideways = Draft::new(Point3::ZERO, Vec3::X, Vec3::X, THETA).unwrap();
        assert_eq!(
            draft_surface(&k, &b, f, &sideways).unwrap().unwrap_err(),
            DraftRefusal::AxisNotAlongPull
        );
        let lying = Draft::new(Point3::ZERO, Vec3::X, Vec3::Z, THETA).unwrap();
        assert_eq!(
            draft_surface(&k, &b, f, &lying).unwrap().unwrap_err(),
            DraftRefusal::AxisInNeutralPlane
        );
    }

    /// A definition that is not the net's (another angle) does not certify it; the net and
    /// its definition moved together still do.
    #[test]
    fn a_moved_input_is_refused_and_a_moved_draft_certifies() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = flat_face(&k, &b, 0, 10.0);
        let mut s = draft_surface(&k, &b, f, &up()).unwrap().unwrap();
        let src = b.face(f).unwrap().surface.as_ref().unwrap();
        let other = DraftDefinition::create(
            &k,
            src,
            true,
            Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, 2.0 * THETA).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            other.recertify(&k, &s),
            Err(SolidError::InvalidInput { .. })
        ));
        let moved = DraftDefinition::create(
            &k,
            src,
            true,
            Draft::new(Point3::new(0.0, 0.0, 1.0), Vec3::Z, Vec3::Z, THETA).unwrap(),
        )
        .unwrap();
        assert!(moved.recertify(&k, &s).is_err());
        let mut turn = Axis2Placement::IDENTITY;
        turn.rotate_about_axis_at_point(0.7, Point3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.6, 0.8));
        s.transform(&k, &turn, None).unwrap();
        assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
    }

    /// The sense proved on the net's corners is the kernel's own normal's: the sign of the
    /// direction away from the axis against the evaluated normal, in the middle of the
    /// domain, for cylinders, frustums and a cone to its apex (a corner with no derivative),
    /// each with its parameters swapped and its linear direction reversed, about a tilted
    /// frame off the origin.
    #[test]
    fn the_proved_sense_is_the_evaluated_normals() {
        use crate::nurbs::knots::Side;
        let k = Kernel::default();
        let tilted = Axis2Placement::new(
            Point3::new(3.0, -2.0, 7.0),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(-0.48, 0.36, 0.8),
        );
        let mut checked = 0;
        for frame in [Axis2Placement::IDENTITY, tilted] {
            for (bot, top) in [(5.0, 5.0), (10.0, 8.0), (4.0, 9.0), (6.0, 0.0)] {
                for swap in [false, true] {
                    for inside in [false, true] {
                        let cone = Cone::create_canonical(&k, &frame, bot, top, 10.0, swap, inside)
                            .unwrap();
                        let axis = cone.canonical().origin;
                        let z = axis.x_axis().cross(axis.y_axis());
                        let surf = Surface::from(cone.clone());
                        let uv = surf
                            .natural_uv_domain_with_nurb(&k)
                            .unwrap()
                            .evaluate(0.5, 0.5);
                        let x = surf.evaluate_point(&k, uv).unwrap();
                        let n = surf
                            .evaluate_normal(&k, uv, Side::Left, Side::Left)
                            .unwrap();
                        let d = x - axis.origin();
                        let radial = d - z * (d.dot(z) / z.dot(z));
                        let proved =
                            net_sense(cone.rev.base(), axis.origin(), axis.x_axis(), axis.y_axis())
                                .unwrap();
                        assert_eq!(
                            proved,
                            Some(radial.dot(n).signum()),
                            "{bot} {top} swap {swap} inside {inside}"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 32);
    }

    /// An interval holding 0 proves no sign; one clear of it does.
    #[test]
    fn a_sign_within_its_rounding_is_not_proved() {
        let tiny = Ivl::from(1.0) - Ivl::from(1.0);
        assert_eq!(proved_sign(tiny), None);
        assert_eq!(proved_sign(Ivl::from(1.0) + Ivl::from(1e-300)), Some(1.0));
        assert_eq!(proved_sign(Ivl::from(-2.0) * Ivl::from(3.0)), Some(-1.0));
        assert_eq!(proved_sign(Ivl::new(f64::NAN, f64::NAN)), None);
        // a plane at 1e-170 radians to the neutral plane: |n x N|^2 underflows, its interval
        // holds 0, so no hinge is proved
        let d = Draft::new(
            Point3::ZERO,
            Vec3::new(1.0, 1e-170, 0.0),
            Vec3::new(1e-7, 0.0, 1.0),
            THETA,
        )
        .unwrap();
        assert_eq!(
            plane_draft(Point3::ZERO, Vec3::X, &d).unwrap_err(),
            DraftRefusal::PlaneParallelToNeutral
        );
    }

    /// A draft steeper than its hinge allows: the hinge x = 10, 0.99 y + 0.141 z = 0 is at
    /// sin alpha = 0.141 to the pull, so 10 degrees (sin 0.174) cannot be reached about it;
    /// 5 degrees (sin 0.087) can.
    #[test]
    fn a_draft_steeper_than_its_hinge_is_refused() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = flat_face(&k, &b, 0, 10.0);
        let n = Vec3::new(0.0, 0.99, 0.141);
        let steep = Draft::new(Point3::ZERO, n, Vec3::Z, 2.0 * THETA).unwrap();
        assert_eq!(
            draft_surface(&k, &b, f, &steep).unwrap().unwrap_err(),
            DraftRefusal::AngleBeyondHinge
        );
        let fine = Draft::new(Point3::ZERO, n, Vec3::Z, THETA).unwrap();
        let s = draft_surface(&k, &b, f, &fine).unwrap().unwrap();
        assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
    }

    /// A face 1e-7 radians off parallel to a neutral plane that holds the pull to 1e-7: its
    /// hinge is proved to exist but not placed to the re-certification's rounding, a typed
    /// refusal (never an `InvalidInput` from the re-certification, nor a NaN hinge).
    #[test]
    fn an_ill_conditioned_hinge_is_refused() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let f = flat_face(&k, &b, 0, 10.0);
        let d = Draft::new(
            Point3::new(3.0, 0.0, 0.0),
            Vec3::new(1.0, 1e-7, 0.0),
            Vec3::new(1e-7, 0.0, 1.0),
            THETA,
        )
        .unwrap();
        assert_eq!(
            draft_surface(&k, &b, f, &d).unwrap().unwrap_err(),
            DraftRefusal::PlaneParallelToNeutral
        );
    }

    /// The pull against a cylinder's axis: a pin pulled down narrows going down, so drafted
    /// about its bottom it widens going up, radius 5 + z tan t.
    #[test]
    fn a_pin_pulled_against_its_axis() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        let f = curved_face(&k, &b);
        let down = Draft::new(Point3::ZERO, Vec3::Z, -Vec3::Z, THETA).unwrap();
        let s = draft_surface(&k, &b, f, &down).unwrap().unwrap();
        assert!(on(
            &k,
            &s,
            &Implicit::Cone {
                origin: Point3::ZERO,
                axis: Vec3::Z,
                radius: 5.0,
                tan_angle: det::tan(THETA)
            }
        ));
        assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
    }

    /// A drafted face's definition moves rigidly or by a uniform scale with its net; a scale
    /// that is not uniform is refused (the kept-definition rule, as for exact rounds), the
    /// surface unchanged.
    #[test]
    fn a_drafted_face_refuses_a_scale_that_is_not_uniform() {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        let f = curved_face(&k, &b);
        let mut s = draft_surface(&k, &b, f, &up()).unwrap().unwrap();
        let before = draft_to_record(&k, &s).unwrap();
        assert!(matches!(
            s.transform(
                &k,
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(1.0, 2.0, 1.0))
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(draft_to_record(&k, &s).unwrap(), before);
        s.transform(
            &k,
            &Axis2Placement::IDENTITY,
            Some(Vec3::new(2.0, 2.0, 2.0)),
        )
        .unwrap();
        let mut turn = Axis2Placement::IDENTITY;
        turn.rotate_about_axis_at_point(0.7, Point3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.6, 0.8));
        s.transform(&k, &turn, None).unwrap();
        assert_eq!(s.procedural_blend().unwrap().recertify(&k).unwrap(), 0.0);
    }

    

    /// A 40 x 40 x 20 block with an r = 1 hole through it at (37, 20), 2 from the x = 40 side.
    /// Drafted 30 degrees inwards about its bottom, that side reaches x = 40 - z tan 30 degrees,
    /// so the hole's wall, which meets the side nowhere, lies inside the band the draft takes
    /// off and over the side itself: the draft would cut through it (#19686).
    #[test]
    fn a_draft_through_a_hole_near_the_side_is_reported() {
        use crate::boolean::api_brep::boolean_difference;
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::ZERO, 40.0, 40.0, 20.0).unwrap();
        let bore = create_cylinder(&mut k, Point3::new(37.0, 20.0, -1.0), 1.0, 22.0).unwrap();
        let mut b = boolean_difference(&mut k, block, bore).unwrap();
        let wall = curved_face(&k, &b);
        let f = flat_face(&k, &b, 0, 40.0);
        let steep = Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, THIRTY).unwrap();
        let s = draft_surface(&k, &b, f, &steep).unwrap().unwrap();
        let through = drafted_through(&k, &mut b, &[f], &[s]).unwrap().unwrap();
        assert_eq!((through.drafted, through.through), (f, wall));
        // the point is on the wall, behind the side's plane and past the drafted one:
        // 40 - z tan 30 degrees < x < 40
        let r = (det::powi(through.at.x - 37.0, 2) + det::powi(through.at.y - 20.0, 2)).sqrt();
        assert!((r - 1.0).abs() < 1e-9, "not on the wall: {:?}", through.at);
        let reached = 40.0 - through.at.z * det::tan(THIRTY);
        assert!(
            reached < through.at.x && through.at.x < 40.0,
            "{:?} {}",
            through.at,
            reached
        );
        assert!(through.depth > 0.0);
    }

    /// The same block with a pocket cut through the x = 40 side, opening y 15..25, z 5..15 and
    /// 5 deep, so that side is a rectangle with a rectangular hole in it and the pocket's floor
    /// is the face at x = 35. The drafted plane does reach past that floor (40 - 15 tan 30
    /// degrees is 31.3), but every point of the floor meets the side's plane inside the
    /// pocket's opening, over no part of the side: the drafted face passes through the empty
    /// pocket and cuts nothing. The box of the side's vertices, which knows only the side's
    /// outer edges, would name the floor.
    #[test]
    fn a_draft_into_the_empty_space_of_a_pocket_is_not_reported() {
        use crate::boolean::api_brep::boolean_difference;
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::ZERO, 40.0, 40.0, 20.0).unwrap();
        let pocket = create_box(&mut k, Point3::new(35.0, 15.0, 5.0), 6.0, 10.0, 10.0).unwrap();
        let mut b = boolean_difference(&mut k, block, pocket).unwrap();
        let f = flat_face(&k, &b, 0, 40.0);
        // the pocket is there, and its floor is a face of its own, meeting the side nowhere
        let floor = flat_face(&k, &b, 0, 35.0);
        assert_ne!(floor, f);
        let steep = Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, THIRTY).unwrap();
        let s = draft_surface(&k, &b, f, &steep).unwrap().unwrap();
        // the drafted plane is the one the case is read against, and it does reach past the floor
        assert!(on(
            &k,
            &s,
            &Implicit::Plane {
                origin: Point3::new(40.0, 0.0, 0.0),
                normal: Vec3::new(det::cos(THIRTY), 0.0, det::sin(THIRTY))
            }
        ));
        let reaches = 40.0 - 15.0 * det::tan(THIRTY);
        assert!(
            reaches < 35.0,
            "the drafted plane does not reach the floor: {reaches}"
        );
        assert_eq!(drafted_through(&k, &mut b, &[f], &[s]).unwrap(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
