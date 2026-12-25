
    use super::*;
    use crate::math::Point3;
    use crate::surface::surface::SurfaceKind;
    use crate::topology::brep::p1 as bp1;
    use crate::topology::EdgeId;

    #[test]
    fn a_translated_rail_encloses_the_inserted_knot() {
        // The middle knot is inserted halfway between the two inner controls.
        let bump = det::powi(2.0, -33);
        let expected = 0.375 + 0.5 * bump;
        let interval = crate::geom::extent1d::Extent1d::from_raw(0.25, 0.75);
        let kernel = Kernel::default();
        for (height, weight) in [(0.0, 1.0), (1e6, 1.0), (1e6, 2.0)] {
            let curve = NlCurve::new(
                [0.0, 0.25, 0.5 + bump, 1.0]
                    .into_iter()
                    .zip([1.0, weight, weight, 1.0])
                    .map(|(z, w)| CPoint::new(w, 0.0, w * (height + z), w))
                    .collect(),
                2,
                vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            )
            .unwrap();
            let frame = Some((&kernel, Vec3::new(1.0, 0.0, height)));
            let pieces = curve_pieces(&curve, interval, frame).unwrap().unwrap();
            assert_eq!(pieces.len(), 2);
            for (piece, knot) in [(&pieces[0], 2), (&pieces[1], 0)] {
                assert_eq!(piece.cp.len(), 3);
                assert_eq!(piece.cp[knot][3], weight);
                let gap = (piece.cp[knot][2] - weight * expected).abs();
                assert!(gap <= piece.err, "at {height}, {gap:e} > {:e}", piece.err);
                // The enclosure must resolve the perturbation at the middle knot.
                assert!(piece.err < 0.5 * weight * bump, "at {height}: {piece:?}");
            }
        }
    }

    #[test]
    fn cancellation_stops_the_edge_hull_diagnostic() {
        use crate::kernel::CancelToken;

        let mut k = Kernel::default();
        let (body, _) = box_faceuses(&mut k, false);
        let edge = body.edge_list()[0];
        let start = edge::start_vertex(&body, edge).unwrap().unwrap();
        let centre = body.vertex(start).unwrap().point;
        assert!(edge_hull_radius(&k, &body, edge, centre).unwrap().is_some());

        k.set_cancel_token(CancelToken::after_polls(2));
        let error = edge_hull_radius(&k, &body, edge, centre).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
    }

    #[test]
    fn a_plane_cylinder_gap_requires_a_strict_finite_bound() {
        let cylinder = |axis, radius| Implicit::Cone {
            origin: Vec3::ZERO,
            axis,
            radius,
            tan_angle: 0.0,
        };
        let apart = |z, q: Implicit, reach| {
            quadric::plane_cylinder_apart_in_ball(Vec3::Z * z, Vec3::Z, &q, Vec3::Z, reach)
        };
        let unit = cylinder(Vec3::X, 1.0);
        assert!(apart(1.25, unit, 2.0));
        assert!(!apart(1.0, unit, 2.0));
        assert!(!apart(0.75, unit, 2.0));
        for reach in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e200] {
            assert!(!apart(1.25, unit, reach));
        }
        assert!(!apart(1.25, cylinder(Vec3::X, 1e200), 2.0));
        assert!(!apart(1.25, cylinder(Vec3::X * 1e-200, 1.0), 2.0));
    }

    /// A hole of radius 5 about the vertical line through (50, 20), under a top at z = 25, and a
    /// side leaning 0.2 per unit of height whose top edge is x = 55, tangent to the hole's rim
    /// at T = (55, 20, 25). Leaning in going up, x = 60 - 0.2 z, the side meets the hole's wall
    /// where 50 + 5 cos φ = 60 - 0.2 z: at z = 50 - 25 cos φ, an ellipse from 25 (at T) up to
    /// 75. Leaning out, x = 50 + 0.2 z, it meets it at z = 25 cos φ, from -25 up to 25 at T:
    /// under the top all round. The heights over the top are the least and the swing, 25:
    /// 0 and -50. The side's plane makes asin(0.2 / √1.04) with the axis.
    #[test]
    fn a_plane_meets_a_cylinder_at_heights_in_closed_form() {
        let bore = |axis, tan_angle| Implicit::Cone {
            origin: Vec3::new(50.0, 20.0, 0.0),
            axis,
            radius: 5.0,
            tan_angle,
        };
        let top = |out: f64| (Vec3::new(0.0, 0.0, 25.0), Vec3::Z * out);
        let rise = |out, wall, normal, q: Implicit| {
            quadric::plane_cylinder_rise(top(out), (wall, normal), &q)
        };
        let holds = |i: Ivl, x: f64| i.lo <= x && x <= i.hi && i.hi - i.lo < 1e-12;
        let (leaning_in, leaning_out) = (Vec3::new(1.0, 0.0, 0.2), Vec3::new(1.0, 0.0, -0.2));
        let (foot_in, foot_out) = (Vec3::new(60.0, 0.0, 0.0), Vec3::new(50.0, 0.0, 0.0));
        // any length of the top's normal gives the same heights
        for out in [1.0, 2.0, 0.125] {
            let r = rise(out, foot_in, leaning_in, bore(Vec3::Z, 0.0)).unwrap();
            assert!(holds(r.least, 0.0), "{:?}", r.least);
            assert!(holds(r.swing, 25.0), "{:?}", r.swing);
            let steep = 0.2 / sqrt(1.04);
            assert!((r.steep - steep).abs() < 1e-15, "{}", r.steep);
            let r = rise(out, foot_out, leaning_out, bore(Vec3::Z, 0.0)).unwrap();
            assert!(holds(r.least, -50.0), "{:?}", r.least);
            assert!(holds(r.swing, 25.0), "{:?}", r.swing);
        }
        // seen from under the top, the meeting that touches it from above lies 50 deep
        let under = rise(-1.0, foot_in, leaning_in, bore(Vec3::Z, 0.0)).unwrap();
        assert!(holds(under.least, -50.0), "{:?}", under.least);
        // an axis a rounding off unit length: the radius is enclosed over the wall's reach
        let long = rise(
            1.0,
            foot_in,
            leaning_in,
            bore(Vec3::Z * (1.0 + 4.0 * f64::EPSILON), 0.0),
        )
        .unwrap();
        assert!(
            long.least.lo <= 0.0 && 0.0 <= long.least.hi,
            "{:?}",
            long.least
        );
        assert!(long.least.hi - long.least.lo < 1e-9, "{:?}", long.least);
        // a wall along the axis meets the cylinder in lines, a cone is not taken, and nothing
        // is said of a degenerate plane
        assert!(rise(1.0, Vec3::X * 55.0, Vec3::X, bore(Vec3::Z, 0.0)).is_none());
        assert!(rise(1.0, foot_in, leaning_in, bore(Vec3::Z, 0.1)).is_none());
        assert!(rise(0.0, foot_in, leaning_in, bore(Vec3::Z, 0.0)).is_none());
        assert!(rise(1.0, foot_in, Vec3::ZERO, bore(Vec3::Z, 0.0)).is_none());
        assert!(rise(f64::NAN, foot_in, leaning_in, bore(Vec3::Z, 0.0)).is_none());
        // sizes past what a square holds, a radius whose square is zero, and no numbers:
        // nothing is enclosed
        let sized = |radius: f64, far: f64| {
            let q = Implicit::Cone {
                origin: Vec3::new(50.0, 20.0, 0.0),
                axis: Vec3::Z,
                radius,
                tan_angle: 0.0,
            };
            quadric::plane_cylinder_rise(top(1.0), (foot_in * far, leaning_in), &q)
        };
        for (radius, far) in [
            (1e200, 1.0),
            (1e-200, 1.0),
            (f64::INFINITY, 1.0),
            (5.0, f64::INFINITY),
            (f64::NAN, 1.0),
        ] {
            assert!(sized(radius, far).is_none(), "{radius} {far}");
        }
        // the height moves five times as far as the hole's wall: u = (-5, 0, 0); the bound
        // is an upper one, a few roundings over
        let r = rise(1.0, foot_in, leaning_in, bore(Vec3::Z, 0.0)).unwrap();
        assert!((r.gain - 5.0).abs() < 1e-12, "{}", r.gain);
    }

    /// The same hole, top and side as surfaces: the walls meet only beyond the top where the
    /// side leans in going up and the body is under the top. The side through a point `e`
    /// inside the rim dips `e / 0.2` under the top: the walls pass through each other there,
    /// unless `e` is within the rounding of the surfaces (32 roundings of the largest
    /// coordinate, 2e-13 at 55), and a side that stops short of the rim does not reach the
    /// wall under the top either. At a lean of 1 degree the same hair is a dip 57 times as
    /// deep, and the rounding allowed under the top grows with it, so the hair that is told
    /// stays the same. Leaning out, or with the body over
    /// the top, the meeting lies in the body; a side along the axis is tangent to the wall,
    /// and one leaning less than the angle for parallel directions counts as tangent. The
    /// side kept as a bilinear net, as the local operation keeps a moved plane it has
    /// extended, is read as the plane it lies on; a net on no plane is not.
    #[test]
    fn a_holes_wall_and_a_leaning_side_meet_only_beyond_the_top_they_touch_at() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as Patch;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let at = Vec3::new(55.0, 20.0, 25.0);
        let top = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.0, 0.0, 25.0),
            Vec3::Z,
        ));
        let frame = Axis2Placement::from_stored(Vec3::new(50.0, 20.0, 0.0), Vec3::X, Vec3::Y);
        let bore = Surface::from(Cone::create_canonical_cylinder(&k, &frame, 5.0).unwrap());
        let side = |inside: f64, lean: f64| {
            Surface::from(crate::surface::plane::Plane::from_normal(
                Point3::new(55.0 - inside, 20.0, 25.0),
                Vec3::new(1.0, 0.0, lean),
            ))
        };
        let beyond = |side: &Surface, out: Vec3| {
            walls_meet_beyond_face(&k, &top, out, [side, &bore], at, 1e-5).unwrap()
        };
        assert!(beyond(&side(0.0, 0.2), Vec3::Z));
        assert!(
            walls_meet_beyond_face(&k, &top, Vec3::Z, [&bore, &side(0.0, 0.2)], at, 1e-5).unwrap()
        );
        assert!(beyond(&side(1e-14, 0.2), Vec3::Z));
        assert!(beyond(&side(-1e-6, 0.2), Vec3::Z));
        assert!(!beyond(&side(1e-9, 0.2), Vec3::Z));
        assert!(!beyond(&side(1e-6, 0.2), Vec3::Z));
        let one_degree = 0.017_455_064_928_217_585;
        assert!(beyond(&side(0.0, one_degree), Vec3::Z));
        assert!(beyond(&side(5e-14, one_degree), Vec3::Z));
        assert!(!beyond(&side(1e-9, one_degree), Vec3::Z));
        assert!(!beyond(&side(0.0, -0.2), Vec3::Z));
        assert!(!beyond(&side(0.0, 0.2), Vec3::Z * -1.0));
        assert!(!beyond(&side(0.0, 0.0), Vec3::Z));
        assert!(!beyond(&side(0.0, 0.001), Vec3::Z));
        // the side x = 60 - 0.2 z as a net over y in [0, 40], z in [0, 25], and the same net
        // with one corner 1 off its plane
        let net = |corner: f64| {
            let row =
                |y: f64, x: f64| vec![CPoint::new(60.0, y, 0.0, NOW), CPoint::new(x, y, 25.0, NOW)];
            let patch = Patch::new(
                vec![row(0.0, 55.0), row(40.0, corner)],
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            Surface::from(BSplineSurface::from_gw_nurb(&patch))
        };
        assert!(beyond(&net(55.0), Vec3::Z));
        assert!(!beyond(&net(54.0), Vec3::Z));
        // two planes, or a face that is no plane, are not this case
        assert!(!walls_meet_beyond_face(
            &k,
            &top,
            Vec3::Z,
            [&side(0.0, 0.2), &side(1.0, 0.2)],
            at,
            1e-5
        )
        .unwrap());
        assert!(
            !walls_meet_beyond_face(&k, &bore, Vec3::Z, [&side(0.0, 0.2), &bore], at, 1e-5)
                .unwrap()
        );
    }

    /// The basin's ruled side: rows 46 long at its rim and 20 at its floor.
    #[test]
    fn a_narrowing_side_is_short_of_its_distance_where_it_narrows() {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        use crate::surface::extend::Continuity;
        let k = Kernel::default();
        let base = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 1,
                control_points: &[
                    Point3::new(20.0, 4.0, 30.0),
                    Point3::new(20.0, 50.0, 30.0),
                    Point3::new(30.0, 20.0, 10.0),
                    Point3::new(30.0, 40.0, 10.0),
                ],
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 2],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        );
        let made = base
            .extended_sides_keeping_parameters(&k, &BoxSide::ALL, Continuity::Ruled, 11.24)
            .unwrap();
        // the rows are 33 at the side's middle, where the extension meets its distance, and
        // 20 at the floor, so the v sides reach 11.24 * 20 / 33 at the floor's end
        let shortest = shortest_across(&k, &base, &made).unwrap().unwrap();
        assert!((shortest - 11.24 * 20.0 / 33.0).abs() <= 1e-6, "{shortest}");
    }

    fn box_faceuses(k: &mut Kernel, inset: bool) -> (Brep, Vec<(FaceId, FaceuseId)>) {
        let brep = crate::primitive::api_primitives::create_box(
            k,
            Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let faceuses = bp1::faces(&brep, None)
            .unwrap()
            .into_iter()
            .map(|f| {
                let fu = super::super::p2::select_offset_faceuse(&brep, f, false, inset, OP);
                (f, fu.unwrap())
            })
            .collect();
        (brep, faceuses)
    }

    /// Across a box's edges (sector angle a right angle) the offsets meet `d` past each
    /// edge, and at its corners `d` past both: `d·√2` from the vertex. Offset inward they meet
    /// as far inside: the same distance from the face.
    #[test]
    fn a_box_offset_either_way_reaches_its_corners_offset() {
        for inset in [false, true] {
            let mut k = Kernel::default();
            let (mut brep, faceuses) = box_faceuses(&mut k, inset);
            for (_, fu) in faceuses {
                let reach = extension_reach(&k, &mut brep, fu, 0.25, &[], 1e-3)
                    .unwrap()
                    .unwrap();
                assert!((reach - 0.25 * sqrt(2.0)).abs() < 1e-12, "{reach}");
            }
        }
    }

    /// A box shelled open at one face: that face stays where it is, and each wall's offset
    /// meets it at the wall's edge (a right angle, `β = 0`). A wall's corner on the open face
    /// lies `d` from its vertex, and its other corners `d·√2`.
    #[test]
    fn an_unmoved_face_is_met_where_it_stands() {
        let mut k = Kernel::default();
        let (mut brep, faceuses) = box_faceuses(&mut k, true);
        let (open, _) = faceuses[0];
        for &(_, fu) in faceuses.iter().filter(|(f, _)| *f != open) {
            let reach = extension_reach(&k, &mut brep, fu, 0.25, &[open], 1e-3)
                .unwrap()
                .unwrap();
            assert!((reach - 0.25 * sqrt(2.0)).abs() < 1e-12, "{reach}");
        }
    }

    /// The signed reach: `d·cot(α/2)` for equal offsets (a right angle `d`, a tangent edge
    /// `0`), `0` for a knife edge (no meeting); an unmoved neighbour at a right angle is met at
    /// the edge, at 60° between normals `dF·c·sin / (1 − c²)` inside.
    #[test]
    fn signed_reach_is_the_foot_of_the_offsets_meeting() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let out = Vec3::X;
        assert!((signed_reach(up, Vec3::X, out, 0.5, 0.5, 1e-3) - 0.5).abs() < 1e-15);
        assert!((signed_reach(up, -Vec3::X, out, 0.5, 0.5, 1e-3) + 0.5).abs() < 1e-15);
        assert_eq!(signed_reach(up, up, out, 0.5, 0.5, 1e-3), 0.0);
        assert_eq!(signed_reach(up, -up, out, 0.5, 0.5, 1e-3), 0.0);
        assert_eq!(signed_reach(up, up, out, 0.5, 0.0, 1e-3), 0.0);
        assert!(signed_reach(up, Vec3::X, out, 0.5, 0.0, 1e-3).abs() < 1e-15);
        let half = sqrt(3.0) / 2.0;
        let tilted = Vec3::new(half, 0.0, 0.5);
        let expected = -0.5 * 0.5 * half / (1.0 - 0.25);
        assert!((signed_reach(up, tilted, out, 0.5, 0.0, 1e-3) - expected).abs() < 1e-15);
        // within the tangency tolerance of tangent, offsets 0.5 apart never meet near
        let nearly = Vec3::new(1e-4, 0.0, (1.0 - 1e-8_f64).sqrt());
        assert_eq!(signed_reach(up, nearly, out, 0.5, 0.0, 1e-3), 0.0);
        assert!(signed_reach(up, nearly, out, 0.5, 0.0, 1e-5).abs() > 1e3);
    }

    /// The corner's foot: perpendicular edges each reached `1` and `2` past put the corner
    /// at `(1, 2)`; edges at 60° reached `d` past both put it on the bisector, `d / cos 30°`
    /// from the vertex, as reached `d` inside; parallel edges, or edges within the tangency
    /// tolerance of tangent, take the larger reach.
    #[test]
    fn corner_reach_is_the_foot_of_the_offset_corner() {
        let end = |reach: f64, outward: Vec3| End { reach, outward };
        let square = corner_reach(end(1.0, Vec3::X), end(2.0, Vec3::Y), 1e-3);
        assert!((square - sqrt(5.0)).abs() < 1e-12);
        let half = sqrt(3.0) / 2.0;
        let sixty = Vec3::new(0.5, half, 0.0);
        let acute = corner_reach(end(1.0, Vec3::X), end(1.0, sixty), 1e-3);
        assert!((acute - 1.0 / half).abs() < 1e-12, "{acute}");
        let inside = corner_reach(end(-1.0, Vec3::X), end(-1.0, sixty), 1e-3);
        assert!((inside - 1.0 / half).abs() < 1e-12, "{inside}");
        let parallel = corner_reach(end(1.0, Vec3::X), end(-3.0, Vec3::X), 1e-3);
        assert_eq!(parallel, 3.0);
        // edges 1e-4 off tangent, within a tolerance of 1e-3: no corner, not 1e4 off
        let nearly = Vec3::new((1.0 - 1e-8_f64).sqrt(), 1e-4, 0.0);
        let tangent = corner_reach(end(1.0, Vec3::X), end(2.0, nearly), 1e-3);
        assert_eq!(tangent, 2.0);
    }

    /// A moved input is refused: an offset that is not finite.
    #[test]
    fn a_non_finite_offset_is_refused() {
        let mut k = Kernel::default();
        let (mut brep, faceuses) = box_faceuses(&mut k, false);
        assert!(extension_reach(&k, &mut brep, faceuses[0].1, f64::NAN, &[], 1e-3).is_err());
    }

    /// The box's face whose plane has unit normal `n` (outward), with its upward face use.
    fn box_face(brep: &Brep, n: Vec3) -> (FaceId, FaceuseId) {
        for f in bp1::faces(brep, None).unwrap() {
            let surface = brep.face(f).unwrap().surface.as_ref().unwrap();
            let SurfaceKind::Plane(plane) = surface.kind() else {
                continue;
            };
            let z = plane.position().z_axis();
            let fu = super::super::p2::select_offset_faceuse(brep, f, false, false, OP).unwrap();
            let up = brep.faceuse(fu).unwrap().orientation != OrientType::Opposite;
            let outward = if up { z } else { -z };
            if (outward - n).length() < 1e-12 {
                return (f, fu);
            }
        }
        panic!("no face of normal {n:?}");
    }

    /// The box [0, 1] x [0, 2] x [0, 3] with its top (z = 3) moved to `top`: each face's
    /// (reach, move).
    fn moved_top(top: &Surface) -> [(f64, f64); 4] {
        let k = Kernel::default();
        let mut kk = Kernel::default();
        let (brep, _) = box_faceuses(&mut kk, false);
        let (top_face, top_fu) = box_face(&brep, Vec3::Z);
        let moved = [(top_face, top)];
        let at = |n: Vec3| {
            let fu = if n == Vec3::Z {
                top_fu
            } else {
                box_face(&brep, n).1
            };
            let found =
                local_extension_reach(&k, &brep, fu, &moved, &[], 1e-3, &mut EdgeBounds::default())
                    .unwrap()
                    .unwrap();
            (found.reach, found.shift)
        };
        [at(Vec3::Z), at(-Vec3::Y), at(-Vec3::X), at(-Vec3::Z)]
    }

    /// The top raised by `h`: the sides meet it `h` above their top edges (and corners), the
    /// top meets the sides `h` above its old edges, both moved `h`; the bottom meets
    /// sides that stay: nothing to reach, nothing moved.
    #[test]
    fn a_raised_top_is_met_as_far_as_it_rose() {
        let h = 0.5;
        let top = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.0, 0.0, 3.0 + h),
            Vec3::Z,
        ));
        let [top, front, left, bottom] = moved_top(&top);
        for (reach, shift) in [top, front, left] {
            assert!((reach - h).abs() < 1e-12, "{reach}");
            assert!((shift - h).abs() < 1e-12, "{shift}");
        }
        assert_eq!(bottom, (0.0, 0.0));
    }

    /// The top tilted by `θ` about the line `y = 1, z = 3`: `z = 3 + (y - 1) tan θ`. The
    /// front (y = 0) meets it `tan θ` below its top edge, and moves `sin θ` there (the
    /// edge's distance from the tilted plane); the left side (x = 0) meets it at its
    /// corners `tan θ` off (along its top edge only `|y - 1| sin θ`); the top's own meetings
    /// are `tan θ` from its old edges at the front and back.
    #[test]
    fn a_tilted_top_is_met_by_its_tangent_at_the_corners() {
        let theta: f64 = 0.3;
        let (s, c) = (det::sin(theta), det::cos(theta));
        let top = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.5, 1.0, 3.0),
            Vec3::new(0.0, -s, c),
        ));
        let [top, front, left, bottom] = moved_top(&top);
        let t = det::tan(theta);
        for (name, (reach, shift)) in [("top", top), ("front", front), ("left", left)] {
            assert!((reach - t).abs() < 1e-12, "{name} reach {reach}");
            assert!((shift - s).abs() < 1e-12, "{name} move {shift}");
        }
        assert_eq!(bottom, (0.0, 0.0));
    }

    /// The pyramid on the square [-1, 1]² with its apex at (0, 0, 1), its side y = -1..0
    /// (`z = 1 + y`) moved in by `δ` along its normal: `z = 1 + y - a`, `a = δ √2`. Four
    /// sides meet at the apex, and the side across it (`z = 1 - y`) shares no edge with the
    /// moved one: its edge neighbours (`z = 1 ∓ x`) and the base stay. The moved side cuts
    /// the apex off, and the side across meets it on a new edge from
    /// (±a/2, a/2, 1 - a/2), `a √3 / 2 = δ √(3/2)` from the apex; the move there is `δ`
    /// (the apex's distance from the moved plane). With only its edge neighbours read, the
    /// side across had neither.
    #[test]
    fn a_side_across_a_four_face_vertex_from_a_moved_one_reaches_its_split() {
        let k = Kernel::default();
        let mut kk = Kernel::default();
        let brep =
            crate::primitive::api_primitives::create_pyramid(&mut kk, Point3::ZERO, 2.0, 1.0)
                .unwrap();
        let s = sqrt(0.5);
        let delta = 0.1;
        let (moved_face, _) = box_face(&brep, Vec3::new(0.0, -s, s));
        let (_, across) = box_face(&brep, Vec3::new(0.0, s, s));
        let n = Vec3::new(0.0, -s, s);
        let plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.0, 0.0, 1.0) - n * delta,
            n,
        ));
        let moved = [(moved_face, &plane)];
        let found = local_extension_reach(
            &k,
            &brep,
            across,
            &moved,
            &[],
            1e-3,
            &mut EdgeBounds::default(),
        )
        .unwrap()
        .unwrap();
        let (reach, shift) = (found.reach, found.shift);
        assert!((reach - delta * sqrt(1.5)).abs() < 1e-12, "{reach}");
        assert!((shift - delta).abs() < 1e-12, "{shift}");
    }

    /// Nothing moved: every face meets its neighbours at its edges.
    #[test]
    fn a_body_nothing_moves_in_needs_no_extension() {
        let k = Kernel::default();
        let mut kk = Kernel::default();
        let (brep, faceuses) = box_faceuses(&mut kk, false);
        for (_, fu) in faceuses {
            let found =
                local_extension_reach(&k, &brep, fu, &[], &[], 1e-3, &mut EdgeBounds::default())
                    .unwrap();
            assert_eq!(found, Some(LocalReach::default()));
        }
    }

    /// A 20 mm cube with its vertical edge at x = y = 20 rounded r 5 (a cylinder about
    /// (15, 15)), and its faces: the round, the face on x = 20 and the bottom.
    fn rounded_cube(k: &mut Kernel) -> (Brep, FaceId, FaceId, FaceId) {
        use crate::blend::fillet_executive::api::fillet_edges;
        use crate::topology::vertex;
        let mut b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 20.0, 20.0, 20.0)
            .unwrap();
        let e = b
            .edges()
            .ids()
            .find(|&e| {
                let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                [s, t].into_iter().flatten().all(|v| {
                    let p = vertex::point(&b, v).unwrap();
                    p.x == 20.0 && p.y == 20.0
                })
            })
            .unwrap();
        fillet_edges(k, &mut b, &[e], 5.0, 1, 1, 1.0).unwrap();
        let mut round = None;
        let mut side = None;
        let mut bottom = None;
        for f in bp1::faces(&b, None).unwrap() {
            let face = b.face(f).unwrap();
            let surface = face.surface.as_ref().unwrap();
            let p = surface
                .evaluate_point(k, face.uv_domain.evaluate(0.5, 0.5))
                .unwrap();
            match surface.kind() {
                SurfaceKind::Cone(_) => round = Some(f),
                SurfaceKind::Plane(_) if (p.x - 20.0).abs() < 1e-9 => side = Some(f),
                SurfaceKind::Plane(_) if p.z.abs() < 1e-9 => bottom = Some(f),
                _ => {}
            }
        }
        (b, round.unwrap(), side.unwrap(), bottom.unwrap())
    }

    fn faceuse_of(b: &Brep, f: FaceId) -> FaceuseId {
        super::super::p2::select_offset_faceuse(b, f, false, false, OP).unwrap()
    }

    /// The reach of `f` with `moved` and `kept`, refused: its reason.
    fn refusal(
        k: &Kernel,
        b: &Brep,
        f: FaceId,
        moved: &[(FaceId, &Surface)],
        kept: &[(FaceId, &Surface)],
    ) -> Option<OffsetFailure> {
        let fu = faceuse_of(b, f);
        let e = local_extension_reach(k, b, fu, moved, kept, 1e-3, &mut EdgeBounds::default())
            .unwrap_err();
        match e.failure().map(|f| &f.reason) {
            Some(crate::error::Reason::Offset(why)) => Some(*why),
            _ => None,
        }
    }

    /// Each face's reach with `moved`.
    fn reach_of(k: &Kernel, b: &Brep, f: FaceId, moved: &[(FaceId, &Surface)]) -> LocalReach {
        local_extension_reach(
            k,
            b,
            faceuse_of(b, f),
            moved,
            &[],
            1e-3,
            &mut EdgeBounds::default(),
        )
        .unwrap()
        .unwrap()
    }

    /// `x` is a certified upper bound of `want` within the B-rep's tolerance.
    fn bounds(b: &Brep, x: f64, want: f64) -> bool {
        x >= want - 1e-9 && x <= want + b.tolerance() + 1e-6
    }

    /// The edge of `b` between faces `f` and `g`.
    fn edge_between(b: &Brep, f: FaceId, g: FaceId) -> EdgeId {
        crate::topology::face::p4::edges(b, f, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                edge::edgeuses(b, e, None, None)
                    .unwrap()
                    .into_iter()
                    .any(|u| eu::face(b, u).unwrap() == Some(g))
            })
            .unwrap()
    }

    /// A plane `z = h` moved off a sphere r 50 about the origin, which it cut at an angle,
    /// is past the sphere above z = 50 or below z = -50: the room is 50 ∓ h (#18564). Within
    /// the sphere, or from a plane that touched it, nothing is decided here; nor for a cone,
    /// whose extent is unbounded. A cylinder r 20 along x spans z = ±20.
    #[test]
    #[allow(clippy::float_cmp)] // exact differences of short decimals
    fn a_plane_moved_past_a_quadrics_extent_names_its_room() {
        let at = |z: f64| Tangent {
            point: Vec3::new(0.0, 0.0, z),
            normal: Vec3::Z,
            raw: Vec3::Z,
        };
        let ball = Implicit::Sphere {
            centre: Vec3::new(0.0, 0.0, 0.0),
            radius: 50.0,
        };
        let tol = 1e-5;
        assert_eq!(past_extent(at(30.0), at(55.0), &ball, tol), Some(20.0));
        assert_eq!(past_extent(at(30.0), at(-60.0), &ball, tol), Some(80.0));
        assert_eq!(past_extent(at(30.0), at(49.0), &ball, tol), None);
        // a plane that touched the sphere at its top, moved off it: a wall closes that gap
        assert_eq!(past_extent(at(50.0), at(51.0), &ball, tol), None);
        let rod = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::X,
            radius: 20.0,
            tan_angle: 0.0,
        };
        assert_eq!(past_extent(at(10.0), at(25.0), &rod, tol), Some(10.0));
        assert_eq!(past_extent(at(20.0), at(25.0), &rod, tol), None);
        let upright = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::Z,
            radius: 20.0,
            tan_angle: 0.0,
        };
        assert_eq!(past_extent(at(10.0), at(1e4), &upright, tol), None);
        let cone = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::X,
            radius: 20.0,
            tan_angle: 0.2,
        };
        assert_eq!(past_extent(at(10.0), at(1e4), &cone, tol), None);
        // a torus about z (R 30, r 8) spans z = ±8; one about x has no extent along z here
        let ring = |axis: Vec3| Implicit::Torus {
            centre: Vec3::new(0.0, 0.0, 0.0),
            axis,
            major: 30.0,
            minor: 8.0,
        };
        assert_eq!(
            past_extent(at(0.0), at(-9.0), &ring(Vec3::Z), tol),
            Some(8.0)
        );
        assert_eq!(
            past_extent(at(2.0), at(9.0), &ring(Vec3::Z), tol),
            Some(6.0)
        );
        assert_eq!(past_extent(at(0.0), at(-3.2), &ring(Vec3::Z), tol), None);
        assert_eq!(past_extent(at(0.0), at(9.0), &ring(Vec3::X), tol), None);
        // an axis tipped within EFF_ZERO lifts a wide torus's major circle (R 1e8 by 5e-13:
        // 5e-5 above r 8): a plane 8.00002 up still meets it, and its room counts the lift
        let tipped = Implicit::Torus {
            centre: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(5e-13, 0.0, 1.0).unitize_or_z(),
            major: 1e8,
            minor: 8.0,
        };
        assert_eq!(past_extent(at(0.0), at(8.00002), &tipped, 1e-6), None);
        let room = past_extent(at(0.0), at(9.0), &tipped, 1e-6);
        assert!(
            room.is_some_and(|r| (8.00005..8.0001).contains(&r)),
            "{room:?}"
        );
    }

    fn plane_at_x(x: f64) -> Surface {
        Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(x, 0.0, 0.0),
            Vec3::X,
        ))
    }

    /// The round's side face (x = 20, tangent to the round along y = 15) moved into the
    /// body by 0.1 meets the round `√(2 r δ − δ²) = √0.99` along it from the old tangent
    /// line (`½ s² / r ≈ δ`), `√(2 r δ) = 1` from the old edge's points, where the tangent
    /// planes, parallel, give nothing; the side's other edges, across right angles, reach
    /// 0.1. The round, which stays, is reached as far at that edge, and the bottom as far
    /// at its corner there (the moved side's line on the bottom meets the round's cylinder
    /// 1 from the vertex). Each moved 0.1. The side and the round cross along their tangent
    /// edge, on every piece of it; the bottom, whose edges with them stay, lists nothing.
    #[test]
    fn a_plane_moved_into_a_round_is_reached_where_it_meets_it() {
        let mut k = Kernel::default();
        let (b, round, side, bottom) = rounded_cube(&mut k);
        let tangent = edge_between(&b, side, round);
        let into = plane_at_x(19.9);
        let moved = [(side, &into)];
        for f in [side, round, bottom] {
            let found = reach_of(&k, &b, f, &moved);
            assert!(bounds(&b, found.reach, 1.0), "{f:?}: {found:?}");
            assert!(bounds(&b, found.shift, 0.1), "{f:?}: {found:?}");
            assert!(found.apart.is_empty(), "{f:?}: {found:?}");
            let crossing: &[EdgeId] = if f == bottom { &[] } else { &[tangent] };
            assert_eq!(found.crossing, crossing, "{f:?}: {found:?}");
        }
    }

    /// The round given the coaxial cylinder r 5.1 (moved out 0.1): the side faces, which
    /// stay, meet it `√(5.1² − 5²) ≈ 1.005` past their tangent edges, the bottom 0.1 past
    /// its arc and `√1.01` at its corners, where the sides' lines on it meet the cylinder.
    /// Each moved 0.1 (the arc's and the tangent lines' distance from the cylinder).
    #[test]
    fn a_round_moved_out_is_reached_on_its_cylinder() {
        let mut k = Kernel::default();
        let (b, round, side, bottom) = rounded_cube(&mut k);
        let wider = Surface::from(
            crate::primitive::api_primitives::create_cylinder_surface(
                &k,
                Point3::new(15.0, 15.0, -1.0),
                5.1,
                22.0,
            )
            .unwrap(),
        );
        let moved = [(round, &wider)];
        let want = sqrt(5.1 * 5.1 - 25.0);
        for f in [side, round, bottom] {
            let found = reach_of(&k, &b, f, &moved);
            assert!(bounds(&b, found.reach, want), "{f:?}: {found:?}");
            assert!(bounds(&b, found.shift, 0.1), "{f:?}: {found:?}");
        }
        // the round crosses both sides, x = 20 and y = 20, along its tangent edges, on every
        // piece of them
        let other_side = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let face = b.face(f).unwrap();
                let surface = face.surface.as_ref().unwrap();
                let p = surface
                    .evaluate_point(&k, face.uv_domain.evaluate(0.5, 0.5))
                    .unwrap();
                matches!(surface.kind(), SurfaceKind::Plane(_)) && (p.y - 20.0).abs() < 1e-9
            })
            .unwrap();
        let tangent = [
            edge_between(&b, side, round),
            edge_between(&b, other_side, round),
        ];
        assert_eq!(reach_of(&k, &b, side, &moved).crossing, tangent[..1]);
        let at_round = reach_of(&k, &b, round, &moved);
        assert!(
            tangent.iter().all(|e| at_round.crossing.contains(e)),
            "{at_round:?}"
        );
    }

    /// A cylinder r 1 from z 0 to 2 (its side one face meeting itself across its seam,
    /// plane caps), its side, caps and seam edge (the edge whose uses are all the side's),
    /// and the coaxial cylinder `r` from z −1 to 3 for the side.
    fn seamed_cylinder(k: &mut Kernel, r: f64) -> (Brep, FaceId, [FaceId; 2], EdgeId, Surface) {
        use crate::primitive::api_primitives as ap;
        let b = ap::create_cylinder(k, Point3::ZERO, 1.0, 2.0).unwrap();
        let wider = Surface::from(
            ap::create_cylinder_surface(k, Point3::new(0.0, 0.0, -1.0), r, 4.0).unwrap(),
        );
        let faces = bp1::faces(&b, None).unwrap();
        let curved = |f: &FaceId| {
            let surface = b.face(*f).unwrap().surface.as_ref().unwrap();
            matches!(surface.kind(), SurfaceKind::Cone(_))
        };
        let side = *faces.iter().find(|f| curved(f)).unwrap();
        let caps: Vec<FaceId> = faces.iter().copied().filter(|f| !curved(f)).collect();
        assert_eq!(caps.len(), 2, "{faces:?}");
        let seams: Vec<EdgeId> = b
            .edges()
            .ids()
            .filter(|&e| edge::faces(&b, e, None).unwrap() == [side])
            .collect();
        assert_eq!(seams.len(), 1, "the side's seam");
        (b, side, [caps[0], caps[1]], seams[0], wider)
    }

    /// The side of a cylinder r 1 given the coaxial cylinder r 2 (moved out 1, across its
    /// seam): each cap's trace in the normal section of its circle, the radial line, meets
    /// the cylinder r 2 1 past the circle, so the side and both caps reach 1, and each
    /// moved 1. The seam is no meeting of two surfaces: the side continues across it, so it
    /// adds nothing beyond the side's own move there (the seam line r 1 is 1 from the
    /// cylinder r 2) and is not apart.
    #[test]
    fn a_seamed_cylinder_moved_out_is_reached_and_its_seam_adds_only_the_move() {
        let mut k = Kernel::default();
        let (b, side, caps, seam, wider) = seamed_cylinder(&mut k, 2.0);
        let moved = [(side, &wider)];
        for f in [side, caps[0], caps[1]] {
            let found = reach_of(&k, &b, f, &moved);
            assert!(bounds(&b, found.reach, 1.0), "{f:?}: {found:?}");
            assert!(bounds(&b, found.shift, 1.0), "{f:?}: {found:?}");
            assert!(found.apart.is_empty(), "{f:?}: {found:?}");
        }
        let Some(Exact::Quadric(q)) = exact_class(&k, &wider, 0.0).unwrap() else {
            panic!("the cylinder r 2 is a quadric");
        };
        let piece = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
            Ok(quadric_distance_piece(over.0, mid.0, dt, &q))
        };
        let (at_seam, apart, _) = edge_interval_maximum(
            &Kernel::default(),
            &b,
            seam,
            &piece,
            b.tolerance(),
            &mut EdgeBounds::default(),
            EdgeQuantity::Shift(None),
            None,
        )
        .unwrap()
        .unwrap();
        assert!(bounds(&b, at_seam, 1.0), "{at_seam}");
        assert!(!apart);
    }

    /// A cap circle of a cylinder r 1 (z 0 and z 2) about the axis of a cylinder or cone is
    /// bounded in closed form, its shift `|1 − (r + t z)| / √(1 + t²)` and its meeting with a
    /// plane across the axis at `zp`, `√((zp − z)² + (r + t zp − 1)²)`, each within the
    /// tolerance of that value and never above the halving's bound; on the cone through the
    /// circle the meeting with the circle's own plane is 0, which the halving does not reach
    /// (#27232), and the two cross, where the halving may leave the crossing undecided. A
    /// plane at or past the apex, or tilted, is left to the halving.
    #[test]
    fn a_circle_about_a_cones_axis_is_bounded_in_closed_form() {
        let mut k = Kernel::default();
        let (b, side, caps, _, _) = seamed_cylinder(&mut k, 2.0);
        let tol = b.tolerance();
        let plane = |z: f64| Tangent {
            point: Vec3::new(0.0, 0.0, z),
            normal: Vec3::Z,
            raw: Vec3::Z,
        };
        let cone = |radius: f64, tan_angle: f64| Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::Z,
            radius,
            tan_angle,
        };
        let search = |e: EdgeId, f: &dyn Fn((Dv, Dv), (Dv, Dv), Ivl) -> Result<PieceBound>| {
            let of = EdgeQuantity::Shift(None);
            edge_interval_maximum(
                &Kernel::default(),
                &b,
                e,
                f,
                tol,
                &mut EdgeBounds::default(),
                of,
                None,
            )
            .unwrap()
        };
        for cap in caps {
            let e = edge_between(&b, side, cap);
            for (radius, tan_angle) in [(1.0, 0.0), (0.5, 0.0), (2.5, 0.0), (1.0, 0.1), (1.0, -0.2)]
            {
                let q = cone(radius, tan_angle);
                let circle = coaxial_circle(&b, e, &q)
                    .unwrap()
                    .expect("a coaxial circle");
                let z = circle.h.mid();
                assert!((z.abs() < 1e-12 || (z - 2.0).abs() < 1e-12) && circle.rho.mid() == 1.0);
                let shift = |_: (Dv, Dv), _: (Dv, Dv), _: Ivl| Ok(coaxial_shift(circle, &q));
                let (closed, _, _) = search(e, &shift).unwrap();
                // every point of the edge, not only its start, has its distance from the
                // axis and its height in the circle's, and its shift under the bound
                let cn = edge_nurbs(&b, e).unwrap().unwrap();
                let span = edge::interval(&b, e).unwrap();
                for i in 0..=64 {
                    let t = span.min() + (span.max() - span.min()) * f64::from(i) / 64.0;
                    let (p, _) = point_and_tangent(&cn, Ivl::from(t)).unwrap().unwrap();
                    let h = p.dot(Dv::constant(Vec3::Z));
                    let rho = p.sub(Dv::constant(Vec3::Z).scale(h));
                    let (rho, h) = (rho.dot(rho).sqrt().v, h.v);
                    let inside = |x: Ivl, of: Ivl| of.lo <= x.lo && x.hi <= of.hi;
                    assert!(
                        inside(rho, circle.rho) && inside(h, circle.h),
                        "{t}: {rho:?} {h:?} {circle:?}"
                    );
                    let g = rho - (Ivl::from(radius) + Ivl::from(tan_angle) * h);
                    let at = g.mig() / (1.0 + tan_angle * tan_angle).sqrt();
                    assert!(at <= closed, "{radius} {tan_angle} {t}: {at} {closed}");
                }
                let want =
                    (1.0 - (radius + tan_angle * z)).abs() / (1.0 + tan_angle * tan_angle).sqrt();
                assert!(
                    bounds(&b, closed, want),
                    "{radius} {tan_angle} {z}: {closed} {want}"
                );
                let halved = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
                    Ok(quadric_distance_piece(over.0, mid.0, dt, &q))
                };
                if let Some((found, _, _)) = search(e, &halved) {
                    assert!(
                        closed <= found + 1e-12,
                        "{radius} {tan_angle}: {closed} {found}"
                    );
                }
                for zp in [0.0, 2.0, 0.5, -0.3, 3.0] {
                    let meeting = coaxial_plane_meeting(circle, plane(zp), &q);
                    let closed_piece = |_: (Dv, Dv), _: (Dv, Dv), _: Ivl| Ok(meeting);
                    let (closed, apart, crosses) = search(e, &closed_piece).unwrap();
                    let across = radius + tan_angle * zp;
                    let want = det::hypot(zp - z, across - 1.0);
                    assert!(
                        bounds(&b, closed, want),
                        "{radius} {tan_angle} {z} {zp}: {closed}"
                    );
                    let halved = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
                        Ok(plane_quadric_piece(over, mid, dt, plane(zp), &q, tol))
                    };
                    if let Some((found, was_apart, was_crossing)) = search(e, &halved) {
                        assert!(
                            closed <= found + 1e-12,
                            "{radius} {tan_angle} {zp}: {closed} {found}"
                        );
                        // the closed form certifies the crossing the halving may leave undecided
                        let case = format!("{radius} {tan_angle} {z} {zp}: {was_crossing}");
                        assert!(!apart && !was_apart && crosses, "{case}");
                    }
                }
            }
        }
        // at the apex (r 1 closing at z 2), past it, and a plane off square: no closed form
        let e = edge_between(&b, side, caps[0]);
        let q = cone(1.0, -0.5);
        let circle = coaxial_circle(&b, e, &q).unwrap().unwrap();
        assert_eq!(
            coaxial_plane_meeting(circle, plane(2.0), &q),
            PieceBound::Unknown
        );
        assert_eq!(
            coaxial_plane_meeting(circle, plane(3.0), &q),
            PieceBound::Unknown
        );
        let tilted = Tangent {
            point: Vec3::new(0.0, 0.0, 0.5),
            normal: Vec3::new(0.6, 0.0, 0.8),
            raw: Vec3::new(0.6, 0.0, 0.8),
        };
        assert_eq!(
            coaxial_plane_meeting(circle, tilted, &q),
            PieceBound::Unknown
        );
        // a circle off the axis is no coaxial circle
        let off = Implicit::Cone {
            origin: Vec3::new(0.25, 0.0, 0.0),
            axis: Vec3::Z,
            radius: 1.0,
            tan_angle: 0.0,
        };
        assert!(coaxial_circle(&b, e, &off).unwrap().is_none());
    }

    /// An edge's bound is taken from [`EdgeBounds`] only for the same quantity on the same
    /// inputs: the seam of a cylinder r 1 against the cylinder r 2, its pieces counted. The
    /// second ask gives the first's bits and bounds no piece; another surface, tolerance or
    /// quantity bounds the edge again, as does an ask after a clear or with no surfaces.
    #[test]
    fn an_edge_bound_is_reused_only_on_the_same_inputs() {
        let mut k = Kernel::default();
        let (b, side, _, seam, wider) = seamed_cylinder(&mut k, 2.0);
        let c = exact_class(&k, &wider, 0.0).unwrap().unwrap();
        let Exact::Quadric(q) = c else {
            panic!("the cylinder r 2 is a quadric");
        };
        let calls = std::cell::Cell::new(0_usize);
        let piece = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
            calls.set(calls.get() + 1);
            Ok(quadric_distance_piece(over.0, mid.0, dt, &q))
        };
        let ask = |bounds: &mut EdgeBounds, tol: f64, of: EdgeQuantity, on: Option<&[u64]>| {
            let before = calls.get();
            let found =
                edge_interval_maximum(&Kernel::default(), &b, seam, &piece, tol, bounds, of, on)
                    .unwrap()
                    .unwrap();
            (found.0.to_bits(), found.1, calls.get() - before)
        };
        let surfaces = exact_bits(&c).unwrap();
        let mut other = surfaces.clone();
        *other.last_mut().unwrap() ^= 1;
        let (tol, shift) = (b.tolerance(), EdgeQuantity::Shift(Some(side)));
        let mut held = EdgeBounds::default();
        let first = ask(&mut held, tol, shift, Some(&surfaces));
        assert!(first.2 > 0, "{first:?}");
        assert_eq!(
            ask(&mut held, tol, shift, Some(&surfaces)),
            (first.0, first.1, 0)
        );
        assert!(ask(&mut held, tol, shift, Some(&other)).2 > 0);
        assert_eq!(ask(&mut held, tol, shift, Some(&other)).2, 0);
        assert!(ask(&mut held, 2.0 * tol, shift, Some(&other)).2 > 0);
        let none = EdgeQuantity::Shift(None);
        assert!(ask(&mut held, tol, none, Some(&surfaces)).2 > 0);
        assert_eq!(
            ask(&mut held, tol, none, Some(&surfaces)),
            (first.0, first.1, 0)
        );
        held.clear();
        assert_eq!(held.held(), 0);
        assert_eq!(ask(&mut held, tol, none, Some(&surfaces)), first);
        for _ in 0..2 {
            assert_eq!(ask(&mut EdgeBounds::default(), tol, shift, None), first);
        }
        let mut unrecorded = EdgeBounds::default();
        assert_eq!(ask(&mut unrecorded, tol, shift, None), first);
        assert_eq!(unrecorded.held(), 0);
    }

    /// What a bound is recorded on ([`bound_inputs`]) tells curves apart by their bits: a
    /// line from 0 to 1 against the same line with its first knot −0 (equal as numbers), a
    /// control point moved, or a weight changed; the same curve gives the same bits.
    #[test]
    fn a_changed_curve_is_another_bound() {
        let line = |u0: f64, x1: f64, w1: f64| NurbsCurve {
            p: 1,
            n: 2,
            u: vec![u0, 0.0, 1.0, 1.0],
            pw: vec![0.0, 0.0, 0.0, 1.0, x1 * w1, 0.0, 0.0, w1],
        };
        let interval = crate::geom::extent1d::Extent1d::from_raw(0.0, 1.0);
        let on = |c: &NurbsCurve| bound_inputs(c, interval, 1e-5, &[7]);
        let base = on(&line(0.0, 1.0, 1.0));
        assert_eq!(on(&line(0.0, 1.0, 1.0)), base);
        for other in [
            line(-0.0, 1.0, 1.0),
            line(0.0, 1.5, 1.0),
            line(0.0, 1.0, 2.0),
        ] {
            assert_ne!(on(&other), base, "{other:?}");
        }
        assert_ne!(
            bound_inputs(&line(0.0, 1.0, 1.0), interval, 1e-5, &[8]),
            base
        );
    }

    /// The side of a cylinder r 1 given the coaxial cylinder one rounding wider: every
    /// face is reached with no refusal, by a certified bound (the true meetings are a
    /// rounding past the circles: the bound stays within the B-rep's tolerance of that
    /// rounding when its pieces converge within the caps, and is a bound past them), and
    /// the move, a rounding along the seam and the circles, within the tolerance.
    #[test]
    fn a_seamed_cylinder_a_rounding_wider_is_reached() {
        let mut k = Kernel::default();
        let r = f64::from_bits(1.0_f64.to_bits() + 1);
        let (b, side, caps, _, wider) = seamed_cylinder(&mut k, r);
        let moved = [(side, &wider)];
        for f in [side, caps[0], caps[1]] {
            let found = local_extension_reach(
                &k,
                &b,
                faceuse_of(&b, f),
                &moved,
                &[],
                1e-3,
                &mut EdgeBounds::default(),
            )
            .unwrap()
            .unwrap();
            assert!(found.reach >= 0.0 && found.reach < 1e-3, "{f:?}: {found:?}");
            assert!(bounds(&b, found.shift, 0.0), "{f:?}: {found:?}");
            assert!(found.apart.is_empty(), "{f:?}: {found:?}");
        }
    }

    /// The side moved out by 0.1, off the round: the plane x = 20.1 passes the cylinder,
    /// whose trace bends away from it, 0.1 off: no extension makes them meet, so their edge
    /// adds nothing and is listed apart (for the side and the round), and the bottom's
    /// corner there has no meeting. The side's other edges reach 0.1; the round reaches
    /// nothing.
    #[test]
    fn a_plane_moved_off_a_round_is_apart() {
        let mut k = Kernel::default();
        let (b, round, side, bottom) = rounded_cube(&mut k);
        let off = plane_at_x(20.1);
        let moved = [(side, &off)];
        let at_side = reach_of(&k, &b, side, &moved);
        assert!(bounds(&b, at_side.reach, 0.1), "{at_side:?}");
        assert_eq!(at_side.apart.len(), 1, "{at_side:?}");
        let at_round = reach_of(&k, &b, round, &moved);
        assert!(bounds(&b, at_round.reach, 0.0), "{at_round:?}");
        assert_eq!(at_round.apart, at_side.apart);
        let at_bottom = reach_of(&k, &b, bottom, &moved);
        assert!(bounds(&b, at_bottom.reach, 0.1), "{at_bottom:?}");
        assert!(at_bottom.apart.is_empty(), "{at_bottom:?}");
        for found in [at_side, at_round, at_bottom] {
            assert!(bounds(&b, found.shift, 0.1), "{found:?}");
            assert!(found.crossing.is_empty(), "{found:?}");
        }
    }

    /// The round replaced by its chord plane x + y = 35 (through both tangent lines): the
    /// bottom's and the round's arc edge (centre (15, 15), r 5) lies off the planes'
    /// line z = 0, x + y = 35 by `(x + y − 35) / √2`, at most `5 − 5 / √2` at the arc's
    /// middle and 0 at its ends, and off the chord plane as far: both bounds hold it
    /// from above, within the B-rep's tolerance. The side meets the chord plane on its old
    /// tangent edge: nothing to reach, nothing moved.
    #[test]
    fn a_curved_edge_between_planes_is_bounded_on_its_control_points() {
        let mut k = Kernel::default();
        let (b, round, side, bottom) = rounded_cube(&mut k);
        let chord = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(17.5, 17.5, 0.0),
            Vec3::new(1.0, 1.0, 0.0).unitize().unwrap(),
        ));
        let moved = [(round, &chord)];
        let want = 5.0 - 5.0 / sqrt(2.0);
        let slack = b.tolerance() + 1e-9;
        for f in [bottom, round] {
            let fu = faceuse_of(&b, f);
            let found =
                local_extension_reach(&k, &b, fu, &moved, &[], 1e-3, &mut EdgeBounds::default())
                    .unwrap()
                    .unwrap();
            for (name, x) in [("reach", found.reach), ("move", found.shift)] {
                assert!(
                    x >= want - 1e-9 && x <= want + slack,
                    "{f:?} {name}: {x} vs {want}"
                );
            }
            assert!(found.apart.is_empty());
        }
        let fu = faceuse_of(&b, side);
        let found =
            local_extension_reach(&k, &b, fu, &moved, &[], 1e-3, &mut EdgeBounds::default())
                .unwrap()
                .unwrap();
        assert!(found.reach <= slack && found.shift <= slack, "{found:?}");
    }

    /// The bottom moved down 0.1: the side x = 20 meets it 0.1 down; at their corner with
    /// the round (20, 15, 0) the side's line on the moved bottom is tangent to the round's
    /// cylinder, roots undecided within rounding, bounded on both: still 0.1 from the
    /// vertex, to the rounding. The round meets the moved bottom 0.1 below its arc.
    #[test]
    fn a_corner_tangent_to_a_round_is_bounded_on_both_roots() {
        let mut k = Kernel::default();
        let (b, round, side, bottom) = rounded_cube(&mut k);
        let lower = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.0, 0.0, -0.1),
            Vec3::Z,
        ));
        let moved = [(bottom, &lower)];
        for f in [side, round] {
            let found = reach_of(&k, &b, f, &moved);
            assert!(bounds(&b, found.reach, 0.1), "{f:?}: {found:?}");
            assert!(bounds(&b, found.shift, 0.1), "{f:?}: {found:?}");
        }
    }

    /// The corner of the planes z = 0 and x = 0.2 with the unit sphere about the origin,
    /// at the vertex (0, 0, 0): their line along y meets it at y = ±√0.96, both 1 from the
    /// vertex; the planes x = 1.1 and z = 0 pass the sphere: no corner; parallel planes
    /// meet in no line: no corner.
    #[test]
    fn a_line_of_two_planes_meets_a_quadric_at_its_nearest_root() {
        let plane = |o: Vec3, n: Vec3| Tangent {
            point: o,
            normal: n,
            raw: n,
        };
        let sphere = Implicit::Sphere {
            centre: Vec3::ZERO,
            radius: 1.0,
        };
        let floor = plane(Vec3::ZERO, Vec3::Z);
        let cut = |x: f64| plane(Vec3::new(x, 0.0, 0.0), Vec3::X);
        let at = |a: Tangent| corner_with_quadric(Vec3::ZERO, floor, a, &sphere, 1e-3, 1e-9);
        let CornerMeeting::Within(r) = at(cut(0.2)) else {
            panic!("no corner");
        };
        assert!((r - 1.0).abs() < 1e-12, "{r}");
        assert_eq!(at(cut(1.1)), CornerMeeting::Nowhere);
        assert_eq!(
            at(plane(Vec3::new(0.0, 0.0, 1.0), Vec3::Z)),
            CornerMeeting::Nowhere
        );
    }

    /// A kept straight edge along z through (10, 0), from the vertex (10, 0, 10), and a
    /// plane tilted 3 degrees about the line x = 5 on z = 10: the line crosses it at
    /// z = 10 + 5 tan 3 degrees, 5 tan 3 degrees from the vertex; an edge 0.4 off the vertex
    /// adds its foot's distance. A plane along the line, or within the tangency tolerance
    /// of it, meets it nowhere near.
    #[test]
    fn a_kept_straight_edge_meets_a_moved_plane_where_its_line_crosses_it() {
        let (s, c) = (
            det::sin(3.0_f64.to_radians()),
            det::cos(3.0_f64.to_radians()),
        );
        let tilted = Tangent {
            point: Vec3::new(5.0, 0.0, 10.0),
            normal: Vec3::new(-s, 0.0, c),
            raw: Vec3::new(-s, 0.0, c),
        };
        let edge = |x: f64| StraightEdge {
            a: Vec3::new(x, 0.0, 0.0),
            b: Vec3::new(x, 0.0, 10.0),
            dev: 0.0,
        };
        let p = Vec3::new(10.0, 0.0, 10.0);
        let want = 5.0 * s / c;
        let CornerMeeting::Within(r) = straight_edge_meets_plane(p, edge(10.0), tilted, 1e-3)
        else {
            panic!("no meeting");
        };
        assert!(r >= want && r - want < 1e-12, "{r} {want}");
        let CornerMeeting::Within(r) = straight_edge_meets_plane(p, edge(10.4), tilted, 1e-3)
        else {
            panic!("no meeting");
        };
        let want = (0.16 + det::powi(5.4 * s / c, 2)).sqrt();
        assert!(r >= want && r - want < 1e-12, "{r} {want}");
        // the curve's distance from its line, over the sine of the line's angle to the plane
        let off = StraightEdge {
            dev: 1e-6,
            ..edge(10.0)
        };
        let CornerMeeting::Within(r) = straight_edge_meets_plane(p, off, tilted, 1e-3) else {
            panic!("no meeting");
        };
        assert!(r >= 5.0 * s / c + 1e-6 / c, "{r}");
        let along = Tangent {
            point: Vec3::new(20.0, 0.0, 0.0),
            normal: Vec3::X,
            raw: Vec3::X,
        };
        assert_eq!(
            straight_edge_meets_plane(p, edge(10.0), along, 1e-3),
            CornerMeeting::Nowhere
        );
        let nearly = Vec3::new(1.0, 0.0, 1e-4).unitize().unwrap();
        let grazing = Tangent {
            point: Vec3::new(20.0, 0.0, 0.0),
            normal: nearly,
            raw: nearly,
        };
        assert_eq!(
            straight_edge_meets_plane(p, edge(10.0), grazing, 1e-3),
            CornerMeeting::Nowhere
        );
    }

    /// A 60 x 40 x 20 block whose top is imprinted along x = 30, the piece x < 30 raised
    /// to z = 21: the two pieces' planes are parallel and 1 apart. Their edge adds nothing
    /// and is listed apart, for either piece; the piece that stays moved nothing itself,
    /// and the raised one is 1 from its old corners.
    #[test]
    fn parallel_planes_apart_are_listed_and_add_nothing() {
        use crate::boolean::api_brep::boolean_with_options;
        use crate::boolean::merge::MergeOptions;
        use crate::geom::a_object::BooleanOperation;
        let mut k = Kernel::default();
        let block =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 60.0, 40.0, 20.0)
                .unwrap();
        let cutter = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(30.0, -1.0, 10.0),
            60.0,
            42.0,
            20.0,
        )
        .unwrap();
        let mut b = boolean_with_options(
            &mut k,
            block,
            cutter,
            BooleanOperation::Imprint,
            MergeOptions::default(),
        )
        .unwrap()
        .result;
        b.refresh_cached_topology();
        let top_piece = |low: bool| {
            bp1::faces(&b, None)
                .unwrap()
                .into_iter()
                .find(|&f| {
                    let face = b.face(f).unwrap();
                    let s = face.surface.as_ref().unwrap();
                    let p = s
                        .evaluate_point(&k, face.uv_domain.evaluate(0.5, 0.5))
                        .unwrap();
                    matches!(s.kind(), SurfaceKind::Plane(_))
                        && (p.z - 20.0).abs() < 1e-9
                        && (p.x < 30.0) == low
                })
                .unwrap()
        };
        let (piece, twin) = (top_piece(true), top_piece(false));
        let raised = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.0, 0.0, 21.0),
            Vec3::Z,
        ));
        let moved = [(piece, &raised)];
        let at = |f: FaceId| {
            local_extension_reach(
                &k,
                &b,
                faceuse_of(&b, f),
                &moved,
                &[],
                1e-3,
                &mut EdgeBounds::default(),
            )
            .unwrap()
            .unwrap()
        };
        let stays = at(twin);
        assert_eq!(stays.apart.len(), 1, "{stays:?}");
        assert!(stays.reach < 1e-9, "{stays:?}");
        assert!((stays.shift - 1.0).abs() < 1e-9, "{stays:?}");
        let rises = at(piece);
        assert_eq!(rises.apart, stays.apart);
        assert!((rises.shift - 1.0).abs() < 1e-9, "{rises:?}");
    }

    /// Nothing moved on the rounded cube: every face meets its neighbours at its edges,
    /// tangent ones too.
    #[test]
    fn a_rounded_body_nothing_moves_in_needs_no_extension() {
        let mut k = Kernel::default();
        let (b, _, _, _) = rounded_cube(&mut k);
        for f in bp1::faces(&b, None).unwrap() {
            let fu = faceuse_of(&b, f);
            let found =
                local_extension_reach(&k, &b, fu, &[], &[], 1e-3, &mut EdgeBounds::default())
                    .unwrap();
            assert_eq!(found, Some(LocalReach::default()));
        }
    }

    /// The round's exact rational form with no analytic label: its bare net.
    fn bare_net(k: &Kernel, b: &Brep, round: FaceId) -> Surface {
        Surface::from(
            as_b_spline(k, b.face(round).unwrap().surface.as_ref().unwrap())
                .unwrap()
                .unwrap()
                .into_owned(),
        )
    }

    /// The round kept as its bare net beside the side moved in by 0.1: as on its cylinder
    /// (`a_plane_moved_into_a_round_is_reached_where_it_meets_it`), the side's trace meets
    /// the net `√(2 r δ) = 1` from the old tangent edge's points, the bottom as far at its
    /// corner there (the bottom's and the moved side's line meets the net), and each moved
    /// 0.1. A plane beside a net, bounded on the net.
    #[test]
    fn a_round_kept_as_its_net_is_reached_where_the_moved_side_meets_it() {
        let mut k = Kernel::default();
        let (b, round, side, bottom) = rounded_cube(&mut k);
        let net = bare_net(&k, &b, round);
        let into = plane_at_x(19.9);
        let moved = [(side, &into)];
        let kept = [(round, &net)];
        for f in [side, round, bottom] {
            let found = local_extension_reach(
                &k,
                &b,
                faceuse_of(&b, f),
                &moved,
                &kept,
                1e-3,
                &mut EdgeBounds::default(),
            )
            .unwrap()
            .unwrap();
            assert!(bounds(&b, found.reach, 1.0), "{f:?}: {found:?}");
            assert!(bounds(&b, found.shift, 0.1), "{f:?}: {found:?}");
            assert!(found.apart.is_empty(), "{f:?}: {found:?}");
        }
    }

    /// Along the tangent edge itself, each normal section's meeting of the side moved in by
    /// 0.1 with the round's bare net is `√0.99` along the side's trace from the foot `0.1`
    /// off the edge point: `√(0.1² + 0.99) = 1` from every point of the edge, which is the
    /// edge's bound ([`plane_net_piece`] over its pieces, without the corners).
    #[test]
    fn a_tangent_edge_is_bounded_on_the_net_by_the_foot_and_the_arc() {
        let mut k = Kernel::default();
        let (b, round, side, _) = rounded_cube(&mut k);
        let net = bare_net(&k, &b, round);
        let Some(Exact::Net(net)) = exact_class(&k, &net, 0.0).unwrap() else {
            panic!("a bare net");
        };
        let tangent = crate::topology::face::p4::edges(&b, side, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                edge::edgeuses(&b, e, None, None)
                    .unwrap()
                    .into_iter()
                    .any(|u| eu::face(&b, u).unwrap() == Some(round))
            })
            .unwrap();
        let into = Tangent {
            point: Vec3::new(19.9, 0.0, 0.0),
            normal: Vec3::X,
            raw: Vec3::X,
        };
        let guess = std::cell::Cell::new(None);
        let piece = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
            Ok(plane_net_piece(over, mid, dt, into, &net, &guess))
        };
        let (reach, apart, _) = edge_interval_maximum(
            &Kernel::default(),
            &b,
            tangent,
            &piece,
            b.tolerance(),
            &mut EdgeBounds::default(),
            EdgeQuantity::Shift(None),
            None,
        )
        .unwrap()
        .unwrap();
        assert!(bounds(&b, reach, 1.0) && !apart, "{reach}");
    }

    /// The round (r 5, axis vertical through (15, 15)) kept as its bare net, and the bottom,
    /// an end face of the round, given the tilted plane `z = −0.2 − 0.05 (x − 15)`. The
    /// round's rulings are vertical, so each point `(x, y, 0)` of the round's bottom edge
    /// meets the plane straight below it, at `|z*| = 0.2 + 0.05 (x − 15)`, most 0.45 at
    /// `(20, 15, 0)`. There the side x = 20, a kept plane holding the net's boundary row,
    /// meets the moved plane in a line that runs along the net's extension past that row
    /// (the side's own plane): their corner is where the row's ruling crosses the moved
    /// plane, 0.45 below. The round reaches that far, at its edge and at that corner; the
    /// bottom reaches as far as its edge with x = 0, where the plane meets x = 0 at z = 0.55.
    #[test]
    fn a_tilted_end_face_beside_a_bare_net_round_is_reached_in_closed_form() {
        let mut k = Kernel::default();
        let (b, round, _, bottom) = rounded_cube(&mut k);
        let net = bare_net(&k, &b, round);
        let tilted = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(15.0, 15.0, -0.2),
            Vec3::new(0.05, 0.0, 1.0),
        ));
        let moved = [(bottom, &tilted)];
        let kept = [(round, &net)];
        let reach = |f: FaceId| {
            local_extension_reach(
                &k,
                &b,
                faceuse_of(&b, f),
                &moved,
                &kept,
                1e-3,
                &mut EdgeBounds::default(),
            )
            .unwrap()
            .unwrap()
            .reach
        };
        let at_round = reach(round);
        assert!(bounds(&b, at_round, 0.45), "{at_round}");
        let at_bottom = reach(bottom);
        assert!(bounds(&b, at_bottom, 0.55), "{at_bottom}");
    }

    /// Along the round's bottom arc alone, each normal section's meeting of the tilted plane
    /// above with the net is on the ruling below the edge point, `0.2 + 0.05 (x − 15)` below
    /// it: the edge's bound is the largest, 0.45 at `x = 20`, within the B-rep's tolerance
    /// ([`plane_net_piece`] over its pieces).
    #[test]
    fn a_net_is_bounded_along_its_rulings_below_a_tilted_plane() {
        let mut k = Kernel::default();
        let (b, round, _, bottom) = rounded_cube(&mut k);
        let net = bare_net(&k, &b, round);
        let Some(Exact::Net(net)) = exact_class(&k, &net, 0.0).unwrap() else {
            panic!("a bare net");
        };
        let arc = crate::topology::face::p4::edges(&b, bottom, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                edge::edgeuses(&b, e, None, None)
                    .unwrap()
                    .into_iter()
                    .any(|u| eu::face(&b, u).unwrap() == Some(round))
            })
            .unwrap();
        let n = Vec3::new(0.05, 0.0, 1.0);
        let tilted = Tangent {
            point: Vec3::new(15.0, 15.0, -0.2),
            normal: n.unitize().unwrap(),
            raw: n,
        };
        let guess = std::cell::Cell::new(None);
        let piece = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
            Ok(plane_net_piece(over, mid, dt, tilted, &net, &guess))
        };
        let (reach, apart, _) = edge_interval_maximum(
            &Kernel::default(),
            &b,
            arc,
            &piece,
            b.tolerance(),
            &mut EdgeBounds::default(),
            EdgeQuantity::Shift(None),
            None,
        )
        .unwrap()
        .unwrap();
        assert!(bounds(&b, reach, 0.45) && !apart, "{reach}");
    }

    /// The same net beside the side moved out by 0.1, off the round: the side's trace passes
    /// the net and meets it nowhere near, which no box proves (on the cylinder the plan
    /// decides it apart, `a_plane_moved_off_a_round_is_apart`): refused as uncertified.
    #[test]
    fn a_plane_moved_off_a_round_kept_as_its_net_is_uncertified() {
        let mut k = Kernel::default();
        let (b, round, side, _) = rounded_cube(&mut k);
        let net = bare_net(&k, &b, round);
        let off = plane_at_x(20.1);
        assert_eq!(
            refusal(&k, &b, side, &[(side, &off)], &[(round, &net)]),
            Some(OffsetFailure::ReachUncertified { face: side })
        );
    }

    /// The de Casteljau split at a half: the quadratic `(0, 1, 4)` splits into
    /// `(0, ½, 1½)` and `(1½, 2½, 4)`, and both halves' ends are points of it.
    #[test]
    fn a_split_keeps_the_curve() {
        let c = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [4.0, 0.0, 0.0, 1.0],
        ];
        let (left, right) = split_at(&c, 0.5);
        let xs = |v: &[[f64; 4]]| v.iter().map(|p| p[0]).collect::<Vec<_>>();
        assert_eq!(xs(&left), vec![0.0, 0.5, 1.5]);
        assert_eq!(xs(&right), vec![1.5, 2.5, 4.0]);
    }

    /// A meeting's distance takes the trace direction's length: the unit sphere and the line
    /// `x0 + τ u` through its centre with `u = (2, 0, 0)` (far from unit, to show the
    /// factor; a trace's own `u` is unit within rounding), its edge point `f` off the centre.
    /// The roots `τ = ±½` are the points `(±1, 0, 0)`, `√(f² + 1)` from the edge point; as
    /// if `|u| = 1` the bound would be `√(f² + ¼)`, below it.
    #[test]
    fn a_meeting_is_as_far_as_its_point_whatever_the_direction_length() {
        let sphere = Implicit::Sphere {
            centre: Vec3::new(0.0, 0.0, 0.0),
            radius: 1.0,
        };
        for f in [0.0, 0.5, 3.0] {
            let line = Trace {
                x0: Dv::constant(Vec3::new(0.0, 0.0, 0.0)),
                foot2: Di::constant(f * f),
                u: Dv::constant(Vec3::new(2.0, 0.0, 0.0)),
            };
            let q = along_line(&sphere, &line).unwrap();
            let plan = plan_of(&line, &q, &sphere, 1e-5);
            assert!(matches!(plan, Plan::Roots { .. }), "{plan:?}");
            let found = planned(&plan, &line, &q).unwrap();
            assert_eq!(found.len(), 2, "{found:?}");
            let exact = f * f + 1.0;
            for g in found {
                assert!(g.v.lo <= exact && exact <= g.v.hi, "{f}: {g:?} {exact}");
            }
        }
    }

    /// A line's meeting with a plane is as far as its point, whatever the direction's
    /// length: the line through the origin along `u = (2, 0, 0)` (far from unit, to show
    /// it; an edge's own `u` is unit within rounding) meets the plane `x = 3` at `(3, 0, 0)`,
    /// `√5` from `p = (1, 1, 0)`; `x0 = (4, 0, 0)` is a point of the line but not `p`'s foot.
    /// A curve `dev` off the line, which is square to the plane, adds `dev` (the sine is
    /// `|u·ν| / (|u| |ν|)` = 1), not `dev / 2`.
    #[test]
    fn a_line_meets_a_plane_as_far_as_its_point_whatever_the_direction_length() {
        let plane = Tangent {
            point: Vec3::new(3.0, 0.0, 0.0),
            normal: Vec3::new(1.0, 0.0, 0.0),
            raw: Vec3::new(1.0, 0.0, 0.0),
        };
        for dev in [0.0, 0.1] {
            let met = line_meets_plane(
                Dv::constant(Vec3::new(1.0, 1.0, 0.0)),
                Dv::constant(Vec3::new(0.0, 0.0, 0.0)),
                Dv::constant(Vec3::new(2.0, 0.0, 0.0)),
                dev,
                plane,
                1e-3,
            );
            let exact = 5.0_f64.sqrt() + dev;
            let CornerMeeting::Within(reach) = met else {
                panic!("{dev}: {met:?}");
            };
            assert!(
                reach >= exact && reach <= exact * (1.0 + 1e-12),
                "{dev}: {reach} {exact}"
            );
        }
    }

    /// A synthetic slab cut to a sphere of radius 3, then bored along z with radius 1.
    /// With `half`, the y = 0 side cuts the circular bore/sphere meetings at corners.
    /// Without it the bore's circular edges have only two incident surfaces, so its
    /// reach exercises the curved-edge bound independently of the corner bound.
    fn spherical_bored_slab(k: &mut Kernel, half: bool) -> (Brep, FaceId) {
        use crate::boolean::api_brep::boolean_with_options;
        use crate::boolean::merge::MergeOptions;
        use crate::curve::curve::Curve;
        use crate::geom::a_object::BooleanOperation;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::primitive::api_primitives as ap;
        // Revolve the two cap endpoints and the bore seam together. The later slab
        // cut cannot touch the full bore, whose radius is strictly less than 2.
        let angle = det::acos(1.0_f64 / 3.0).to_degrees();
        let arc = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &crate::geom::axis2_placement::Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Z),
                3.0,
                -angle,
                angle,
                crate::nurbs::b_spline_curve::NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let span = arc.natural_interval();
        let bottom = arc.evaluate_point(k, span.min()).unwrap();
        let top = arc.evaluate_point(k, span.max()).unwrap();
        let side = Curve::from(BSplineCurve::create_line_segment(3, top, bottom).unwrap());
        let ring = crate::sweep::api_brep::create_rotational_sweep(
            k,
            &[Some(&side), Some(&arc)],
            Point3::ZERO,
            Vec3::Z,
            360.0,
            true,
        )
        .unwrap();
        let slab = ap::create_box(
            k,
            Point3::new(-2.0, if half { 0.0 } else { -2.0 }, -4.0),
            4.0,
            if half { 2.0 } else { 4.0 },
            8.0,
        )
        .unwrap();
        let b = boolean_with_options(
            k,
            ring,
            slab,
            BooleanOperation::Intersection,
            MergeOptions::default(),
        )
        .unwrap()
        .result;
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        let bore = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(exact_class(k, b.face(f).unwrap().surface.as_ref().unwrap(), 0.0).unwrap(),
                Some(Exact::Quadric(Implicit::Cone { radius, tan_angle, .. }))
                    if (radius - 1.0).abs() < 1e-10 && tan_angle.abs() < 1e-10)
            })
            .unwrap();
        (b, bore)
    }

    /// On the sphere, the new bore r(z) = 1 + t z meets z² + r(z)² = 9.
    /// The two meridian displacements from the old circles z = ±√8 are closed form.
    fn spherical_bore_reach(slope: f64) -> f64 {
        [-1.0, 1.0]
            .into_iter()
            .map(|sign| {
                let z = (-slope + sign * sqrt(8.0 + 9.0 * slope * slope)) / (1.0 + slope * slope);
                let dr = slope * z;
                let dz = z - sign * sqrt(8.0);
                sqrt(dr * dr + dz * dz)
            })
            .fold(0.0, f64::max)
    }

    fn drafted_bore(k: &Kernel) -> Surface {
        Surface::from(
            crate::primitive::api_primitives::create_cone_surface(
                k,
                Point3::new(0.0, 0.0, -4.0),
                0.8,
                1.2,
                8.0,
            )
            .unwrap(),
        )
    }

    /// Let B = 1 + t² and a = 1, R = 3. The cap intersections solve
    /// Bz² + 2at z + a² - R² = 0, with roots (-at ± √(R²B-a²))/B.
    /// Integrating the annular area π[R²-z²-(a+tz)²] between those roots gives
    /// V(t) = (4π/3)(R²B-a²)^(3/2)/B². Hence ΔV = V(t)-V(0).
    /// The cone stays inside x,y = ±2 at both cap intersections for these angles,
    /// so the slab clips the same exterior volume before and after; it cancels.
    /// The half slab has exactly half the change by reflection in y = 0.
    fn spherical_bored_slab_draft_volume(half: bool, degrees: f64) {
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::offset::draft::{draft_surface, Draft};
        use crate::topology::brep::{local_operation::local_operation_simple, p2};
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let (mut b, bore) = spherical_bored_slab(&mut k, half);
        let before = brep_volume_default(&k, &mut b, 1e-7).unwrap();
        let angle = degrees.to_radians();
        let draft = Draft::new(Point3::ZERO, Vec3::Z, Vec3::Z, angle).unwrap();
        let cone = draft_surface(&k, &b, bore, &draft).unwrap().unwrap();
        local_operation_simple(&mut k, &mut b, &[bore], vec![cone]).unwrap();
        assert!(p2::is_closed_manifold(&b).unwrap());
        assert!(p2::is_manifold_solid(&b).unwrap());
        let after = brep_volume_default(&k, &mut b, 1e-7).unwrap();
        let t = det::tan(angle);
        let big_b = 1.0 + t * t;
        let delta = 4.0 * core::f64::consts::PI / 3.0
            * (det::powf(9.0 * big_b - 1.0, 1.5) / (big_b * big_b) - det::powf(8.0_f64, 1.5));
        let expected = before + delta * if half { 0.5 } else { 1.0 };
        println!("spherical bore half={half}, angle={degrees}: before={before:.12}, after={after:.12}, expected={expected:.12}");
        // Absolute integration error is far below the smallest (1 degree) change.
        assert!(
            (after - expected).abs() < 1e-5,
            "half={half}, angle={degrees}: before={before}, after={after}, expected={expected}"
        );
    }

    #[test]
    fn a_full_spherical_bored_slab_drafts_one_degree_to_its_closed_form_volume() {
        spherical_bored_slab_draft_volume(false, 1.0);
    }

    #[test]
    fn a_full_spherical_bored_slab_drafts_five_degrees_to_its_closed_form_volume() {
        spherical_bored_slab_draft_volume(false, 5.0);
    }

    #[test]
    fn a_half_spherical_bored_slab_drafts_one_degree_to_its_closed_form_volume() {
        spherical_bored_slab_draft_volume(true, 1.0);
    }

    #[test]
    fn a_half_spherical_bored_slab_drafts_five_degrees_to_its_closed_form_volume() {
        spherical_bored_slab_draft_volume(true, 5.0);
    }

    /// A 1000 x 200 x 1 plate about the origin less a blind hole r 0.2, 0.4 deep, at
    /// (`x`, 0), its top face offset 0.4 (the stress corpus's S0475): the plate grows to
    /// 1.4 and the hole to 0.8 deep, `V = 1000 · 200 · 1.4 − π 0.2² 0.8`, with the faces,
    /// edges and vertices it had (the box's 6, 12 and 8, the hole's wall and floor, its
    /// two rims and seam and their two vertices). The reach of the top's rim is bounded
    /// from the rim's enclosures over pieces of it, a rational circle 0.2 across hundreds
    /// from the origin.
    fn plate_with_hole_offset(x: f64) {
        use crate::boolean::api_brep::boolean_difference;
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::offset::offset_faces::OffsetFacesExecutive;
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        use crate::surface::plane::Plane;
        let mut k = Kernel::default();
        let plate =
            create_box(&mut k, Point3::new(-500.0, -100.0, 0.0), 1000.0, 200.0, 1.0).unwrap();
        let hole = create_cylinder(&mut k, Point3::new(x, 0.0, 0.6), 0.2, 1.4).unwrap();
        let mut b = boolean_difference(&mut k, plate, hole).unwrap();
        let top: Vec<FaceId> = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| {
                let face = b.face(f).unwrap();
                let s = face.surface.as_ref().unwrap();
                s.is_kind_of(Plane::TYPE).unwrap()
                    && (s.evaluate_point(&k, face.uv_domain.mid()).unwrap().z - 1.0).abs() < 1e-9
            })
            .collect();
        assert_eq!(top.len(), 1);
        let mut ex = OffsetFacesExecutive::new();
        let made = ex.offset_faces(&mut k, &mut b, &top, 0.4);
        assert!(made.is_ok(), "x {x}: {made:?}");
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 8, "x {x}");
        assert_eq!(b.edges().ids().count(), 15, "x {x}");
        assert_eq!(bp1::vertices(&b, None).unwrap().len(), 10, "x {x}");
        let volume = brep_volume_default(&k, &mut b, 1e-7).unwrap();
        let expected = 1000.0 * 200.0 * 1.4 - core::f64::consts::PI * 0.04 * 0.8;
        assert!(
            (volume - expected).abs() < 1e-6,
            "x {x}: {volume} against {expected}"
        );
    }

    #[test]
    fn a_plate_top_offset_beside_a_small_hole_far_from_the_origin_moves() {
        for x in [-200.0, -300.0, -490.0] {
            plate_with_hole_offset(x);
        }
    }

    /// A half torus, R 30 and r 8 about z less everything below z = 0 (the stress corpus's
    /// S1499, #21474), its flat face and its torus face.
    fn half_torus(k: &mut Kernel) -> (Brep, FaceId, FaceId) {
        use crate::boolean::api_brep::boolean_difference;
        use crate::primitive::api_primitives::{create_box, create_torus};
        use crate::surface::plane::Plane;
        let torus = create_torus(k, Point3::ZERO, 30.0, 8.0).unwrap();
        let below = create_box(k, Point3::new(-40.0, -40.0, -9.0), 80.0, 80.0, 9.0).unwrap();
        let b = boolean_difference(k, torus, below).unwrap();
        let faces = bp1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 2);
        let is_flat = |f: FaceId| {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            s.is_kind_of(Plane::TYPE).unwrap()
        };
        let flat = faces.iter().copied().find(|&f| is_flat(f)).unwrap();
        let ring = faces.iter().copied().find(|&f| !is_flat(f)).unwrap();
        (b, flat, ring)
    }

    /// [`half_torus`]'s flat face moved `d` along its outward normal (down) by the offset.
    fn half_torus_flat_face_offset(k: &mut Kernel, d: f64) -> Result<Brep> {
        use crate::offset::offset_faces::OffsetFacesExecutive;
        let (mut b, flat, _) = half_torus(k);
        OffsetFacesExecutive::new().offset_faces(k, &mut b, &[flat], d)?;
        Ok(b)
    }

    /// [`half_torus`]'s flat face moved to z = −d: the torus goes on past the cut, and the
    /// moved plane meets it in each meridian where the tube's circle about ρ = 30 does,
    /// ρ = 30 ± √(64 − d²), on the side of the tube each rim is on. Both faces' reach is the
    /// chord from the rim, `√((8 − √(64 − d²))² + d²)`, the same at the inner and outer rim
    /// and all round them. Each moved d (the rims' distance from the moved plane).
    #[test]
    fn a_half_toruss_flat_face_moved_is_reached_where_the_torus_meets_it() {
        use crate::surface::plane::Plane;
        let mut k = Kernel::default();
        let (b, flat, ring) = half_torus(&mut k);
        for d in [0.2, 3.2, 7.5] {
            let down = Surface::from(Plane::from_normal(Point3::new(0.0, 0.0, -d), Vec3::Z));
            let moved = [(flat, &down)];
            let chord = (det::powi(8.0 - (64.0 - d * d).sqrt(), 2) + d * d).sqrt();
            for f in [flat, ring] {
                let found = reach_of(&k, &b, f, &moved);
                // certified by a sign change a little past the meeting: above the chord, and
                // within 10⁻³ of it (the piece caps stop the halving there)
                let near = found.reach >= chord - 1e-9 && found.reach <= chord * (1.0 + 1e-3);
                assert!(near, "d {d}, {f:?}: {found:?}, chord {chord}");
                assert!(bounds(&b, found.shift, d), "d {d}, {f:?}: {found:?}");
            }
        }
    }

    /// Moved 9 down, past the tube's bottom at z = −8, the flat face meets the torus nowhere:
    /// refused, naming the 8 it could move.
    #[test]
    fn a_half_toruss_flat_face_moved_past_the_tube_names_its_room() {
        let mut k = Kernel::default();
        let e = half_torus_flat_face_offset(&mut k, 9.0).unwrap_err();
        match e.failure().map(|f| &f.reason) {
            Some(crate::error::Reason::Offset(OffsetFailure::PastSide { largest, .. })) => {
                assert!((largest - 8.0).abs() < 1e-9, "{largest}");
            }
            other => panic!("{other:?}: {e:?}"),
        }
    }

    /// #22804: moving [`half_torus`]'s flat face outward (up to nearly the tube's full
    /// radius) or inward builds a 2-face manifold solid at the exact Pappus volume.
    #[test]
    fn a_half_toruss_flat_face_moves_outward_and_inward_to_the_cut_volume() {
        use crate::mass::integrator::properties::brep_volume_default;
        let (major, minor) = (30.0_f64, 8.0_f64);
        let pi = core::f64::consts::PI;
        for d in [0.2, 3.2, 7.5, -2.0] {
            let mut k = Kernel::default();
            let mut b =
                half_torus_flat_face_offset(&mut k, d).unwrap_or_else(|e| panic!("d {d}: {e:?}"));
            assert!(
                crate::topology::brep::p2::is_manifold_solid(&b).unwrap(),
                "d {d}"
            );
            assert_eq!(bp1::faces(&b, None).unwrap().len(), 2, "d {d}");
            let volume = brep_volume_default(&k, &mut b, 1e-7).unwrap();
            let expected = pi * pi * major * minor * minor
                + 2.0
                    * pi
                    * major
                    * (d * (minor * minor - d * d).sqrt() + minor * minor * det::asin(d / minor));
            assert!(
                (volume - expected).abs() < 1e-4,
                "d {d}: {volume} against {expected}"
            );
        }
    }

    /// [`half_torus`]'s torus face given the coaxial torus of minor radius `8 + d` (its
    /// offset by `d`) beside the flat face, which stays at z = 0 and cuts the tube square:
    /// the new tube meets the plane `|d|` from each rim, in the plane, and each rim is `|d|`
    /// from the new torus (it read "no certified bound": a moved torus had none).
    #[test]
    fn a_half_toruss_ring_face_moved_is_reached_where_its_tube_meets_the_flat_face() {
        use crate::primitive::api_primitives::create_torus_surface;
        let mut k = Kernel::default();
        let (b, flat, ring) = half_torus(&mut k);
        for d in [0.5_f64, 2.0, -0.5, -3.0] {
            let tube = create_torus_surface(&k, Point3::ZERO, 30.0, 8.0 + d).unwrap();
            let tube = Surface::from(tube);
            let moved = [(ring, &tube)];
            let by = d.abs();
            for f in [flat, ring] {
                let found = reach_of(&k, &b, f, &moved);
                // certified, so above; within the part the halving stops at
                assert!(within(found.reach, by), "d {d}, {f:?}: {found:?}");
                assert!(within(found.shift, by), "d {d}, {f:?}: {found:?}");
            }
        }
    }

    /// `x` is an upper bound of `want` within a sixteenth of it ([`Slack::Part`]).
    fn within(x: f64, want: f64) -> bool {
        x >= want - 1e-9 && x <= want * 1.0625
    }

    /// A torus that is not a ring (its tube passes its axis) has no distance bound here:
    /// moved, it stays refused.
    #[test]
    fn a_moved_torus_that_is_no_ring_stays_uncertified() {
        let ring = |major: f64, minor: f64| Implicit::Torus {
            centre: Point3::ZERO,
            axis: Vec3::Z,
            major,
            minor,
        };
        let at = Dv::constant(Vec3::new(38.5, 0.0, 0.0));
        let gap = torus_distance(&ring(30.0, 8.0), at).unwrap();
        assert!(gap.v.lo <= 0.5 && 0.5 <= gap.v.hi && gap.v.hi - gap.v.lo < 1e-12);
        let inside = torus_distance(&ring(30.0, 8.0), Dv::constant(Vec3::new(0.0, 25.0, 3.0)));
        let depth = 8.0 - 34.0_f64.sqrt();
        let inside = inside.unwrap().v;
        assert!(inside.lo <= -depth && -depth <= inside.hi && inside.hi - inside.lo < 1e-12);
        assert!(torus_distance(&ring(8.0, 8.0), at).is_none());
        assert!(torus_distance(&ring(8.0, 30.0), at).is_none());
        assert!(torus_distance(&ring(30.0, 0.0), at).is_none());
        assert!(torus_distance(&ring(f64::NAN, 8.0), at).is_none());
        // an axis whose stored length is a rounding off 1: the ring about its direction, and
        // the equation's surface within a rounding of it
        let third = 1.0 / 3.0_f64.sqrt();
        let tipped = Implicit::Torus {
            centre: Point3::ZERO,
            axis: Vec3::new(third, third, third),
            major: 30.0,
            minor: 8.0,
        };
        let slack = torus_axis_slack(Vec3::new(third, third, third), 30.0, 8.0).unwrap();
        assert!((0.0..1e-13).contains(&slack), "{slack}");
        assert!(torus_axis_slack(Vec3::Z, 30.0, 8.0).is_some_and(|s| s <= 0.0));
        // a point 39 from the centre square to the axis is 1 outside the tube
        let out = Vec3::new(1.0, -1.0, 0.0) * (39.0 / 2.0_f64.sqrt());
        let gap = torus_distance(&tipped, Dv::constant(out)).unwrap().v;
        assert!(
            gap.lo <= 1.0 && 1.0 <= gap.hi && gap.hi - gap.lo < 1e-11,
            "{gap:?}"
        );
        // an axis far from unit length, or a tube nearly closing the hole, has no slack bound
        assert!(torus_axis_slack(Vec3::new(0.0, 0.0, 2.0), 30.0, 8.0).is_none());
        assert!(torus_axis_slack(Vec3::new(third, third, third), 8.0, 8.0 - 1e-12).is_none());
        // on the axis nothing is known: no finite bound
        let on_axis = quadric_gap(&ring(30.0, 8.0), Dv::constant(Vec3::new(0.0, 0.0, 1.0)));
        assert!(!on_axis.hi.is_finite());
        assert!(point_distance(Vec3::new(0.0, 0.0, 1.0), &Exact::Torus(ring(30.0, 8.0))).is_none());
    }

    /// The distance from a cylinder is bounded on its equation with the axis as stored. On an
    /// axis 1e-6 too long the surface is √(25 + δ h²) from the axis at the height h, 0.196
    /// outside its radius 5 at h = 1000; on a unit axis the bound is the plain distance.
    #[test]
    fn a_cylinders_distance_is_bounded_on_its_axis_as_stored() {
        let still = V3 {
            x: Ivl::from(0.0),
            y: Ivl::from(0.0),
            z: Ivl::from(0.0),
        };
        let at = Dv::of(
            V3 {
                x: Ivl::from(10.0),
                y: Ivl::from(0.0),
                z: Ivl::from(1000.0),
            },
            still,
        );
        let gap = |length: f64| {
            let axis = Vec3::new(0.0, 0.0, length);
            let pin = Implicit::Cone {
                origin: Point3::ZERO,
                axis,
                radius: 5.0,
                tan_angle: 0.0,
            };
            surface_gap(&Exact::Quadric(pin), at)
        };
        assert!(within(gap(1.0), 5.0));
        let length = 1.0 + 1e-6;
        let delta = length * length - 1.0;
        let nearest = 10.0 - f64::sqrt(25.0 + delta * 1e6);
        assert!(nearest < 4.81);
        let found = gap(length);
        assert!(found < nearest && found > nearest - 0.3, "{found}");
    }

    /// (solidcraft#32412) A ring `(8, 2.5)` flat about the origin is proved clear of a wall 6
    /// from its centre circle, of a pin and a ball 7 and 9.8 from it, and of a second ring's
    /// tube 3.1 from it; not of any of them 2.4 from the circle (inside the tube), nor of a
    /// cone, whose distance is not bounded here, nor where it is no ring.
    #[test]
    fn a_moved_ring_is_proved_clear_of_the_faces_that_are_not_its_neighbours() {
        let k = Kernel::default();
        let ring = Implicit::Torus {
            centre: Point3::ZERO,
            axis: Vec3::Z,
            major: 8.0,
            minor: 2.5,
        };
        let wall = |y: f64| {
            Exact::Plane(Tangent {
                point: Vec3::new(0.0, y, 0.0),
                normal: Vec3::Y,
                raw: Vec3::new(0.0, 3.0, 0.0),
            })
        };
        let pin = |radius: f64, tan_angle: f64| {
            Exact::Quadric(Implicit::Cone {
                origin: Point3::new(20.0, 0.0, -5.0),
                axis: Vec3::Z,
                radius,
                tan_angle,
            })
        };
        let ball = |radius: f64| {
            Exact::Quadric(Implicit::Sphere {
                centre: Point3::new(0.0, 0.0, 10.0),
                radius,
            })
        };
        let other = |minor: f64| {
            Exact::Torus(Implicit::Torus {
                centre: Point3::new(22.0, 0.0, 1.0),
                axis: Vec3::Z,
                major: 10.0,
                minor,
            })
        };
        let clear = |c: &[Exact]| ring_clear_of(&k, &ring, c, 1e-6).unwrap();
        assert!(clear(&[]));
        assert!(clear(&[
            wall(14.0),
            wall(-14.0),
            pin(5.0, 0.0),
            ball(3.0),
            other(1.0)
        ]));
        // 2.4 from the centre circle: within the tube
        assert!(!clear(&[wall(14.0), wall(10.4)]));
        assert!(!clear(&[pin(9.6, 0.0)]));
        assert!(!clear(&[ball(164.0_f64.sqrt() - 2.4)]));
        // the second ring's centre circle passes (12, 0, 1), √17 from (8, 0, 0): its tube 2.4,
        // then 2.6 from the first's centre circle
        assert!(!clear(&[other(17.0_f64.sqrt() - 2.4)]));
        assert!(clear(&[other(17.0_f64.sqrt() - 2.6)]));
        // a plane through the ring, a cone, and a torus that is no ring
        let tilted = Exact::Plane(Tangent {
            point: Vec3::new(0.0, 0.0, 0.5),
            normal: Vec3::new(0.6, 0.0, 0.8),
            raw: Vec3::new(0.6, 0.0, 0.8),
        });
        assert!(!clear(&[tilted]));
        assert!(!clear(&[pin(5.0, 0.1)]));
        let lemon = Implicit::Torus {
            centre: Point3::ZERO,
            axis: Vec3::Z,
            major: 2.0,
            minor: 2.5,
        };
        assert!(!ring_clear_of(&k, &lemon, &[wall(14.0)], 1e-6).unwrap());
    }

    /// The half torus's ring face offset by `d` builds the half torus of tube radius `8 + d`,
    /// `π² R (8 + d)²` (Pappus), on its flat face as it stands.
    #[test]
    fn a_half_toruss_ring_face_offsets_to_the_half_torus_of_its_new_tube() {
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::offset::offset_faces::OffsetFacesExecutive;
        let pi = core::f64::consts::PI;
        for d in [0.5_f64, 2.0, -0.5, -3.0] {
            let mut k = Kernel::default();
            let (mut b, _, ring) = half_torus(&mut k);
            OffsetFacesExecutive::new()
                .offset_faces(&mut k, &mut b, &[ring], d)
                .unwrap_or_else(|e| panic!("d {d}: {e:?}"));
            assert!(
                crate::topology::brep::p2::is_manifold_solid(&b).unwrap(),
                "d {d}"
            );
            assert_eq!(bp1::faces(&b, None).unwrap().len(), 2, "d {d}");
            let volume = brep_volume_default(&k, &mut b, 1e-7).unwrap();
            let expected = pi * pi * 30.0 * (8.0 + d) * (8.0 + d);
            assert!(
                (volume - expected).abs() < 1e-4,
                "d {d}: {volume} against {expected}"
            );
        }
    }

    /// A cylinder r 10 from z = −10 to 10 with a ring R 10, r 3 about its middle: the tube's
    /// outer half stands out of the wall, which it meets square at z = ±3. Its torus faces
    /// (the tube's face in pieces along its seams) and the two wall faces beside them.
    fn ringed_cylinder(k: &mut Kernel) -> (Brep, Vec<FaceId>, Vec<FaceId>) {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::{create_cylinder, create_torus};
        use crate::surface::plane::Plane;
        use crate::surface::torus::Torus;
        let cylinder = create_cylinder(k, Point3::new(0.0, 0.0, -10.0), 10.0, 20.0).unwrap();
        let torus = create_torus(k, Point3::ZERO, 10.0, 3.0).unwrap();
        let b = boolean_union(k, cylinder, torus).unwrap();
        let faces = bp1::faces(&b, None).unwrap();
        let is = |f: FaceId, kind: i64| {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            s.is_kind_of(kind).unwrap()
        };
        let ring: Vec<FaceId> = faces
            .iter()
            .copied()
            .filter(|&f| is(f, Torus::TYPE))
            .collect();
        let walls: Vec<FaceId> = faces
            .iter()
            .copied()
            .filter(|&f| !is(f, Torus::TYPE) && !is(f, Plane::TYPE))
            .collect();
        assert!(!ring.is_empty());
        assert_eq!(walls.len(), 2);
        (b, ring, walls)
    }

    /// [`ringed_cylinder`]'s ring given the coaxial torus of tube radius `3 + d`: in each
    /// meridian the new tube meets the wall at z = ±(3 + d), `|d|` along the wall from the
    /// old rim, and the rim is `|d|` from the new torus. Proved for the torus and the cylinder
    /// as for two quadrics (it read "no certified bound"); the ring's pieces, one torus in
    /// several faces, meet each other where they stand.
    #[test]
    fn a_ring_on_a_cylinder_moved_is_reached_where_its_tube_meets_the_wall() {
        use crate::primitive::api_primitives::create_torus_surface;
        let mut k = Kernel::default();
        let (b, ring, walls) = ringed_cylinder(&mut k);
        for d in [0.5_f64, 1.5, -0.5, -1.5] {
            let tube = create_torus_surface(&k, Point3::ZERO, 10.0, 3.0 + d).unwrap();
            let tube = Surface::from(tube);
            let moved: Vec<(FaceId, &Surface)> = ring.iter().map(|&f| (f, &tube)).collect();
            let by = d.abs();
            for &f in ring.iter().chain(&walls) {
                let found = reach_of(&k, &b, f, &moved);
                assert!(within(found.reach, by), "d {d}, {f:?}: {found:?}");
                assert!(within(found.shift, by), "d {d}, {f:?}: {found:?}");
            }
        }
    }

    /// [`ringed_cylinder`]'s ring offset by `d` builds the cylinder with the outer half of
    /// the tube of radius `t = 3 + d`: `π 10² 20 + π² 10 t² + 4π t³ / 3` (Pappus on the half
    /// disk, its centroid `4t / 3π` out from the wall).
    #[test]
    fn a_ring_on_a_cylinder_offsets_to_the_ring_of_its_new_tube() {
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::offset::offset_faces::OffsetFacesExecutive;
        let pi = core::f64::consts::PI;
        for d in [0.5_f64, 1.5, -0.5, -1.5] {
            let mut k = Kernel::default();
            let (mut b, ring, _) = ringed_cylinder(&mut k);
            let faces = bp1::faces(&b, None).unwrap().len();
            OffsetFacesExecutive::new()
                .offset_faces(&mut k, &mut b, &ring, d)
                .unwrap_or_else(|e| panic!("d {d}: {e:?}"));
            assert!(
                crate::topology::brep::p2::is_manifold_solid(&b).unwrap(),
                "d {d}"
            );
            assert_eq!(bp1::faces(&b, None).unwrap().len(), faces, "d {d}");
            let volume = brep_volume_default(&k, &mut b, 1e-7).unwrap();
            let t = 3.0 + d;
            let expected = pi * 100.0 * 20.0 + pi * pi * 10.0 * t * t + 4.0 * pi * t * t * t / 3.0;
            assert!(
                (volume - expected).abs() < 1e-4,
                "d {d}: {volume} against {expected}"
            );
        }
    }

    /// The torus's equation encloses the rounding of its radii's products. At the centre it is
    /// `(R² − r²)²`; with `R` the double above `r` = 0.3, `R² − r² = (R − r)(R + r)` and
    /// `R − r` is exact, while `R * R - r * r` in plain arithmetic is off by a sixth of it.
    #[test]
    fn a_toruss_equation_encloses_the_rounding_of_its_radii() {
        let (major, minor) = (0.1 + 0.2, 0.3);
        let torus = Implicit::Torus {
            centre: Vec3::ZERO,
            axis: Vec3::Z,
            major,
            minor,
        };
        let (f, _) = quadric::value_and_gradient(&torus, [Ivl::from(0.0); 3]).unwrap();
        let root = Ivl::from(major - minor) * (Ivl::from(major) + Ivl::from(minor));
        let want = root * root;
        assert!(f.lo <= want.lo && want.hi <= f.hi, "{f:?} against {want:?}");
    }

    /// A ring's rim on the wall beside it is as far from the moved tube all along it, so
    /// halving its bound on to the tolerance ran every piece down to [`MAX_INTERVALS`], each
    /// a certificate on the torus's quartic. To within a part of the reach
    /// ([`Slack::Part`]) it is bounded in far fewer pieces, still above the meeting (0.5
    /// along the wall for the tube grown by 0.5); and it is recorded, so the rim's other
    /// face evaluates no piece.
    #[test]
    fn a_rings_rim_on_a_wall_is_bounded_in_few_pieces_and_once() {
        use crate::primitive::api_primitives::create_torus_surface;
        let mut k = Kernel::default();
        let (b, ring, walls) = ringed_cylinder(&mut k);
        let tol = b.tolerance();
        let tube = Surface::from(create_torus_surface(&k, Point3::ZERO, 10.0, 3.5).unwrap());
        let Some(Exact::Torus(torus)) = exact_class(&k, &tube, tol).unwrap() else {
            panic!("a torus");
        };
        let wall = walls[0];
        let side = b.face(wall).unwrap().surface.as_ref().unwrap();
        let Some(Exact::Quadric(cylinder)) = exact_class(&k, side, tol).unwrap() else {
            panic!("a cylinder");
        };
        let rim = crate::topology::face::p4::edges(&b, wall, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                edge::edgeuses(&b, e, None, None)
                    .unwrap()
                    .into_iter()
                    .any(|u| eu::face(&b, u).unwrap().is_some_and(|f| ring.contains(&f)))
            })
            .unwrap();
        let calls = std::cell::Cell::new(0_usize);
        let piece = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
            calls.set(calls.get() + 1);
            quadric_pair_piece(&k, over, mid, dt, &cylinder, &torus)
        };
        let pair = EdgeQuantity::Meeting(Some(wall), Some(wall));
        let mut surfaces = exact_bits(&Exact::Quadric(cylinder)).unwrap();
        surfaces.extend(exact_bits(&Exact::Torus(torus)).unwrap());
        let ask = |slack: Slack, held: &mut EdgeBounds| {
            let before = calls.get();
            let (reach, apart, _) = edge_interval_maximum_to(
                &Kernel::default(),
                &b,
                rim,
                &piece,
                tol,
                slack,
                held,
                pair,
                Some(&surfaces),
            )
            .unwrap()
            .unwrap();
            assert!(!apart);
            (reach, calls.get() - before)
        };
        let mut held = EdgeBounds::default();
        let (reach, pieces) = ask(Slack::Part, &mut held);
        assert!(within(reach, 0.5), "{reach}");
        assert!(pieces < 512, "{pieces} pieces");
        let (again, none) = ask(Slack::Part, &mut held);
        assert_eq!((again.to_bits(), none), (reach.to_bits(), 0));
        // on to the tolerance, the same rim takes many times the pieces for a bound no
        // extension needs
        let (tight, many) = ask(Slack::Tolerance, &mut EdgeBounds::default());
        assert!(tight <= reach && tight >= 0.5 - 1e-9, "{tight}");
        assert!(many > 8 * pieces, "{many} against {pieces}");
    }

    /// A wall moved beside a kept net, their edge as far from their meeting all along it (a
    /// spring's wall beside its flank; here a rim beside the ring's tube as its bare net),
    /// is bounded to within a part of the reach ([`Slack::Part`]), from either face, not
    /// halved on to the tolerance ([`MAX_INTERVALS`] pieces). The wall grown by 0.5 meets
    /// the tube of radius 3 at `√(3² - 0.5²)` over its middle, `3 - √8.75` along the axis and
    /// 0.5 across it from the rim.
    #[test]
    fn a_wall_moved_beside_a_net_is_bounded_to_a_part_of_the_reach() {
        let mut k = Kernel::default();
        let (b, ring, walls) = ringed_cylinder(&mut k);
        let nets: Vec<(FaceId, Surface)> = ring.iter().map(|&f| (f, bare_net(&k, &b, f))).collect();
        let kept: Vec<(FaceId, &Surface)> = nets.iter().map(|(f, s)| (*f, s)).collect();
        let grown = Surface::from(
            crate::primitive::api_primitives::create_cylinder_surface(
                &k,
                Point3::new(0.0, 0.0, -12.0),
                10.5,
                24.0,
            )
            .unwrap(),
        );
        let moved: Vec<(FaceId, &Surface)> = walls.iter().map(|&f| (f, &grown)).collect();
        let along = 3.0 - 8.75_f64.sqrt();
        let want = (0.25 + along * along).sqrt();
        for f in [walls[0], ring[0]] {
            let mut held = EdgeBounds::default();
            let fu = faceuse_of(&b, f);
            let found = local_extension_reach(&k, &b, fu, &moved, &kept, 1e-3, &mut held)
                .unwrap()
                .unwrap();
            assert!(found.reach >= want - 1e-9, "{found:?} against {want}");
            assert!(within(found.reach, want), "{found:?} against {want}");
            let slacks: Vec<_> = held
                .held
                .iter()
                .filter(|((_, of), _)| matches!(of, EdgeQuantity::Meeting(..)))
                .map(|(_, bound)| bound.on.last().copied())
                .collect();
            assert!(slacks.contains(&Some(2)), "{slacks:?}");
        }
    }

    /// A ball on a block with no ring beside it moves without a proof of any face it does not
    /// touch: of the block's six faces only the top, which its foot is on, is read.
    #[test]
    fn a_moved_ball_with_no_ring_beside_it_reads_no_face_but_its_neighbours() {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::{create_box, create_sphere};
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(-20.0, -20.0, -10.0), 40.0, 40.0, 10.0).unwrap();
        let ball = create_sphere(&mut k, Point3::ZERO, 6.0).unwrap();
        let b = boolean_union(&mut k, block, ball).unwrap();
        let tol = b.tolerance();
        let surface = |f: FaceId| b.face(f).unwrap().surface.as_ref().unwrap();
        let is_ball = |f: &FaceId| {
            matches!(
                exact_class(&k, surface(*f), tol).unwrap(),
                Some(Exact::Quadric(Implicit::Sphere { .. }))
            )
        };
        let all = bp1::faces(&b, None).unwrap();
        let caps: Vec<FaceId> = all.iter().copied().filter(is_ball).collect();
        assert_eq!((all.len() - caps.len(), caps.is_empty()), (6, false));
        let new = Exact::Quadric(Implicit::Sphere {
            centre: Point3::ZERO,
            radius: 6.5,
        });
        for &own in &caps {
            let read = std::cell::RefCell::new(Vec::new());
            let class = |g: FaceId| {
                read.borrow_mut().push(g);
                if caps.contains(&g) {
                    return Ok(Some(new.clone()));
                }
                exact_class(&k, surface(g), tol)
            };
            assert!(moved_face_clear_by(&k, &b, own, &new, &class, tol).unwrap());
            let flat = |g: &&FaceId| !caps.contains(g);
            assert_eq!(read.borrow().iter().filter(flat).count(), 1);
        }
    }

    /// A ring R 30, r 8 about z through the origin joined to the block x ≤ 0, z ≤ 0, whose
    /// top and side hold the ring's centre: three quarters of the tube stand out, and the top,
    /// the side and the ring meet on the block's edge at (0, ±22, 0) and (0, ±38, 0). Its
    /// ring faces, its top faces (inside and outside the ring) and its side.
    fn ring_through_an_edge(k: &mut Kernel) -> (Brep, Vec<FaceId>, Vec<FaceId>, FaceId) {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::{create_box, create_torus};
        let block = create_box(k, Point3::new(-50.0, -50.0, -20.0), 50.0, 100.0, 20.0).unwrap();
        let torus = create_torus(k, Point3::ZERO, 30.0, 8.0).unwrap();
        let b = boolean_union(k, block, torus).unwrap();
        let (mut rings, mut tops, mut sides) = (Vec::new(), Vec::new(), Vec::new());
        for f in bp1::faces(&b, None).unwrap() {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            match exact_class(k, s, b.tolerance()).unwrap() {
                Some(Exact::Torus(_)) => rings.push(f),
                Some(Exact::Plane(t)) if t.point.z.abs() < 1e-9 && t.normal.z.abs() > 0.9 => {
                    tops.push(f);
                }
                Some(Exact::Plane(t)) if t.point.x.abs() < 1e-9 && t.normal.x.abs() > 0.9 => {
                    sides.push(f);
                }
                _ => {}
            }
        }
        assert_eq!((tops.len(), sides.len()), (2, 1));
        assert!(!rings.is_empty());
        (b, rings, tops, sides[0])
    }

    /// [`ring_through_an_edge`]'s ring given the coaxial torus of tube radius `8 + d`: the
    /// new tube meets the top `|d|` from each rim, the side `|d|` from each of its circles,
    /// and both at once `|d|` along the block's edge from each corner. A corner of two
    /// planes and a torus is proved as one of a plane, a torus and a quadric, the second
    /// plane in the quadric's place (it read "no certified bound").
    #[test]
    fn a_ring_through_a_blocks_edge_moved_is_reached_at_its_corners_on_two_planes() {
        use crate::primitive::api_primitives::create_torus_surface;
        let mut k = Kernel::default();
        let (b, rings, tops, side) = ring_through_an_edge(&mut k);
        for d in [0.5_f64, -0.5, 2.0] {
            let tube = create_torus_surface(&k, Point3::ZERO, 30.0, 8.0 + d).unwrap();
            let tube = Surface::from(tube);
            let moved: Vec<(FaceId, &Surface)> = rings.iter().map(|&f| (f, &tube)).collect();
            let by = d.abs();
            for &f in rings.iter().chain(&tops).chain([&side]) {
                let found = reach_of(&k, &b, f, &moved);
                assert!(within(found.reach, by), "d {d}, {f:?}: {found:?}");
                assert!(within(found.shift, by), "d {d}, {f:?}: {found:?}");
            }
        }
    }

    /// Three balls that overlap, r 10 about the origin, r 9 about (12, 0, 0) and r 8 about
    /// (6, 10, 0): each two meet in a circle about their centres' line, and all three at two
    /// corners. The first ball given the radius `10 + d`: its circle with each neighbour moves
    /// in every section through their centres' line from `(x, h)` to `(x', h')`,
    /// `x = (c² + r² − s²) / 2c` along the line and `h = √(r² − x²)` off it, and the corners
    /// move to where the three new spheres meet. Three quadrics no two of which are parallel
    /// had no bound at a vertex: proved by the two quadrics' certificate with the third's
    /// equation in the plane's place.
    #[test]
    fn a_corner_of_three_balls_is_reached_where_the_three_spheres_meet() {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::create_sphere;
        let mut k = Kernel::default();
        let first = create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let second = create_sphere(&mut k, Point3::new(12.0, 0.0, 0.0), 9.0).unwrap();
        let third = create_sphere(&mut k, Point3::new(6.0, 10.0, 0.0), 8.0).unwrap();
        let b = boolean_union(&mut k, first, second).unwrap();
        let b = boolean_union(&mut k, b, third).unwrap();
        let on_first = |f: FaceId| {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            matches!(
                exact_class(&k, s, b.tolerance()).unwrap(),
                Some(Exact::Quadric(Implicit::Sphere { centre, .. })) if centre.length() < 1e-9
            )
        };
        let faces = bp1::faces(&b, None).unwrap();
        let balls: Vec<FaceId> = faces.iter().copied().filter(|&f| on_first(f)).collect();
        assert!(!balls.is_empty());
        // the circle of spheres r and s, their centres c apart: along the line and off it
        let circle = |r: f64, s: f64, c: f64| {
            let x = (c * c + r * r - s * s) / (2.0 * c);
            (x, (r * r - x * x).sqrt())
        };
        // the corner above z = 0 of the three spheres, the first of radius r
        let corner = |r: f64| {
            let x = (r * r - 81.0 + 144.0) / 24.0;
            let y = (r * r - 64.0 + 136.0 - 12.0 * x) / 20.0;
            Vec3::new(x, y, (r * r - x * x - y * y).sqrt())
        };
        for d in [0.5_f64, -0.5] {
            let ball = create_sphere(&mut k, Point3::ZERO, 10.0 + d).unwrap();
            let whole = bp1::faces(&ball, None).unwrap()[0];
            let grown = ball.face(whole).unwrap().surface.clone().unwrap();
            let moved: Vec<(FaceId, &Surface)> = balls.iter().map(|&f| (f, &grown)).collect();
            let along = |s: f64, c: f64| {
                let ((x, h), (y, g)) = (circle(10.0, s, c), circle(10.0 + d, s, c));
                ((x - y) * (x - y) + (h - g) * (h - g)).sqrt()
            };
            let want = along(9.0, 12.0)
                .max(along(8.0, 136.0_f64.sqrt()))
                .max((corner(10.0 + d) - corner(10.0)).length());
            for &f in &balls {
                let found = reach_of(&k, &b, f, &moved);
                assert!(
                    within(found.reach, want),
                    "d {d}, {f:?}: {found:?} against {want}"
                );
                assert!(within(found.shift, d.abs()), "d {d}, {f:?}: {found:?}");
            }
        }
    }

    #[test]
    fn cancelling_a_quadric_solve_does_not_cache_an_uncertified_edge() {
        use crate::kernel::CancelToken;
        let mut k = Kernel::default();
        let (b, bore) = spherical_bored_slab(&mut k, false);
        let sphere = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    exact_class(&k, b.face(f).unwrap().surface.as_ref().unwrap(), 0.0).unwrap(),
                    Some(Exact::Quadric(Implicit::Sphere { .. }))
                )
            })
            .unwrap();
        let e = edge_between(&b, bore, sphere);
        let cone = exact_class(&k, &drafted_bore(&k), 0.0).unwrap().unwrap();
        let ball = exact_class(&k, b.face(sphere).unwrap().surface.as_ref().unwrap(), 0.0)
            .unwrap()
            .unwrap();
        let (Exact::Quadric(a), Exact::Quadric(c)) = (&cone, &ball) else {
            panic!("quadrics")
        };
        let mut surfaces = exact_bits(&cone).unwrap();
        surfaces.extend(exact_bits(&ball).unwrap());
        let of = EdgeQuantity::Meeting(Some(bore.min(sphere)), Some(bore.max(sphere)));
        let mut held = EdgeBounds::default();
        let calls = std::cell::Cell::new(0);
        let token = CancelToken::after_polls(2);
        k.set_cancel_token(token.clone());
        {
            let piece = |over, mid, dt| {
                calls.set(calls.get() + 1);
                quadric_pair_piece(&k, over, mid, dt, a, c)
            };
            let err = edge_interval_maximum(
                &Kernel::default(),
                &b,
                e,
                &piece,
                b.tolerance(),
                &mut held,
                of,
                Some(&surfaces),
            )
            .unwrap_err();
            assert!(matches!(err, SolidError::Cancelled { .. }), "{err:?}");
        }
        assert_eq!(token.polls(), Some(2)); // Newton entered, then cancelled mid-solve.
        assert_eq!(calls.get(), 1);
        assert_eq!(held.held(), 0);
        k.clear_cancel_token();
        let piece = |over, mid, dt| {
            calls.set(calls.get() + 1);
            quadric_pair_piece(&k, over, mid, dt, a, c)
        };
        let first = edge_interval_maximum(
            &Kernel::default(),
            &b,
            e,
            &piece,
            b.tolerance(),
            &mut held,
            of,
            Some(&surfaces),
        )
        .unwrap();
        assert!(first.is_some());
        assert!(calls.get() > 1, "cleared cancellation must solve afresh");
        let solved = calls.get();
        assert_eq!(
            edge_interval_maximum(
                &Kernel::default(),
                &b,
                e,
                &piece,
                b.tolerance(),
                &mut held,
                of,
                Some(&surfaces)
            )
            .unwrap(),
            first
        );
        assert_eq!(calls.get(), solved, "the successful solve is cached");
    }

    /// At the tangent equator of the old sphere/cylinder, replacing r = 3 by
    /// r(z) = 2.99 - 0.05z gives z = (0.299 ± √0.3296)/2.005.
    /// The negative root (~-0.137) is nearer the old edge than the positive (~0.435)
    /// but is on the sphere's continuation, outside its retained upper hemisphere.
    #[test]
    fn a_curved_tangent_crossing_refuses_an_uncertified_branch() {
        use crate::primitive::api_primitives as ap;
        use crate::topology::brep::local_operation::local_operation_simple;
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let sphere = ap::create_sphere(&mut k, Point3::ZERO, 3.0).unwrap();
        let cylinder = ap::create_cylinder(&mut k, Point3::new(0.0, 0.0, -3.0), 3.0, 3.0).unwrap();
        let mut b = crate::boolean::api_brep::boolean_union(&mut k, sphere, cylinder).unwrap();
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        let side = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    exact_class(&k, b.face(f).unwrap().surface.as_ref().unwrap(), 0.0).unwrap(),
                    Some(Exact::Quadric(Implicit::Cone { .. }))
                )
            })
            .unwrap();
        // Draft the original cylinder so the replacement keeps its seam frame and UV
        // period. At z = -0.2 its radius stays 3, hence r(z) = 2.99 - 0.05z.
        let draft = crate::offset::draft::Draft::new(
            Point3::new(0.0, 0.0, -0.2),
            Vec3::Z,
            Vec3::Z,
            det::atan(0.05_f64),
        )
        .unwrap();
        let cone = crate::offset::draft::draft_surface(&k, &b, side, &draft)
            .unwrap()
            .unwrap();
        let err = local_operation_simple(&mut k, &mut b, &[side], vec![cone]).unwrap_err();
        assert_eq!(
            err.offset_failure(),
            Some(&OffsetFailure::TangentBranchUncertified),
            "{err:?}"
        );
    }

    #[test]
    fn a_drafted_bore_meets_spherical_ends_along_certified_curved_edges() {
        let mut k = Kernel::default();
        let (b, bore) = spherical_bored_slab(&mut k, false);
        let cone = drafted_bore(&k);
        let found = reach_of(&k, &b, bore, &[(bore, &cone)]);
        let expected = spherical_bore_reach(0.05);
        // The capped interval refinement may leave a conservative excess; the reach
        // must enclose the exact meeting, and remain below twice that displacement.
        assert!(found.reach >= expected - 1e-10, "{found:?}, {expected}");
        assert!(found.reach < 2.0 * expected, "{found:?}, {expected}");
        assert!(found.apart.is_empty());
        let spherical_edges: Vec<_> = crate::topology::face::p4::edges(&b, bore, None, false, None)
            .unwrap()
            .into_iter()
            .filter(|&e| {
                edge::edgeuses(&b, e, None, None)
                    .unwrap()
                    .into_iter()
                    .any(|u| {
                        eu::face(&b, u).unwrap().is_some_and(|f| {
                            matches!(
                                exact_class(&k, b.face(f).unwrap().surface.as_ref().unwrap(), 0.0)
                                    .unwrap(),
                                Some(Exact::Quadric(Implicit::Sphere { .. }))
                            )
                        })
                    })
            })
            .collect();
        assert!(spherical_edges.len() >= 2);
        assert!(
            spherical_edges.iter().all(|e| found.crossing.contains(e)),
            "{found:?}"
        );
    }

    #[test]
    fn a_drafted_bore_meets_a_plane_and_sphere_at_certified_curved_corners() {
        let mut k = Kernel::default();
        let (b, bore) = spherical_bored_slab(&mut k, true);
        let cone = drafted_bore(&k);
        let expected = spherical_bore_reach(0.05);
        let mut saw_corner = false;
        for f in bp1::faces(&b, None).unwrap() {
            if let Some(Exact::Plane(plane)) =
                exact_class(&k, b.face(f).unwrap().surface.as_ref().unwrap(), 0.0).unwrap()
            {
                if plane.normal.y.abs() > 0.99 && plane.point.y.abs() < 1e-10 {
                    let found = reach_of(&k, &b, f, &[(bore, &cone)]);
                    assert!(bounds(&b, found.reach, expected), "{found:?}, {expected}");
                    saw_corner = true;
                }
            }
        }
        assert!(saw_corner);
    }

    #[test]
    fn a_bore_tangent_to_or_past_its_spherical_end_remains_uncertified() {
        let mut k = Kernel::default();
        for half in [false, true] {
            let (b, bore) = spherical_bored_slab(&mut k, half);
            for radius in [3.0, 3.1] {
                let tangent = Surface::from(
                    crate::primitive::api_primitives::create_cylinder_surface(
                        &k,
                        Point3::new(0.0, 0.0, -4.0),
                        radius,
                        8.0,
                    )
                    .unwrap(),
                );
                assert_eq!(
                    refusal(&k, &b, bore, &[(bore, &tangent)], &[]),
                    Some(OffsetFailure::ReachUncertified { face: bore })
                );
                if half {
                    let side = bp1::faces(&b, None).unwrap().into_iter().find(|&f| {
                        matches!(exact_class(&k, b.face(f).unwrap().surface.as_ref().unwrap(), 0.0).unwrap(),
                            Some(Exact::Plane(plane)) if plane.normal.y.abs() > 0.99 && plane.point.y.abs() < 1e-10)
                    }).unwrap();
                    assert_eq!(
                        refusal(&k, &b, side, &[(bore, &tangent)], &[]),
                        Some(OffsetFailure::ReachUncertified { face: side })
                    );
                }
            }
        }
    }

    #[test]
    fn a_quadric_meeting_on_the_wrong_cone_nappe_is_not_certified() {
        let k = Kernel::default();
        let cone = Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius: -1.0,
            tan_angle: 0.0,
        };
        let sphere = Implicit::Sphere {
            centre: Vec3::ZERO,
            radius: 3.0,
        };
        let section = quadric::Section::corner(Vec3::new(1.0, 0.0, sqrt(8.0)), Vec3::ZERO, Vec3::Y);
        assert!(
            quadric::meet(&k, &cone, &sphere, section, section, Ivl::from(0.0))
                .unwrap()
                .is_none()
        );
    }

    /// Two rounds of radius 5 touching along x = 5, y = 0, the second moved 1 nearer: they cross
    /// on y = ±√(25 − 4.5²), one ruling on each side of the old edge. With the moved one's axis a
    /// rounding off the other's their radical plane is skewed
    /// ([`quadric::Radical::is_skewed`]): it holds the meeting only with an allowance, and the
    /// section at one point does not decide for the whole edge, so nothing is claimed.
    #[test]
    fn rounds_on_axes_a_rounding_apart_are_not_proved_to_cross_apart() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let round = |x: f64, tilt: f64| {
            let frame = Axis2Placement::from_stored(
                Vec3::new(x, 0.0, 0.0),
                Vec3::X,
                Vec3::new(0.0, 1.0, tilt),
            );
            Surface::from(Cone::create_canonical_cylinder(&k, &frame, 5.0).unwrap())
        };
        let (kept, old) = (round(0.0, 0.0), round(10.0, 0.0));
        let apart = |moved: &Surface| {
            let at = Vec3::new(5.0, 0.0, 1.0);
            cylinders_cross_apart(&k, [&kept, &old], [&kept, moved], at, Vec3::Y, 1e-5).unwrap()
        };
        assert!(apart(&round(9.0, 0.0)));
        let skewed = round(9.0, 4.4e-16);
        let class = |s: &Surface| match exact_class(&k, s, 1e-5).unwrap() {
            Some(Exact::Quadric(q)) => q,
            _ => panic!("no cylinder"),
        };
        let radical = quadric::Radical::of(&class(&kept), &class(&skewed)).unwrap();
        assert!(radical.is_skewed());
        assert!(!apart(&skewed));
    }

    /// Two cylinders of radius 2 on Z about (∓1, 0, 0), the second's axis a rounding off Z
    /// (radical plane x = 0, skewed: [`quadric::Radical::is_skewed`]), and a plane x + z = z0
    /// at 45° to it: they meet on x = 0, z = z0, y = ±√3, the corner's own point. Near the
    /// cylinders' origins (z0 = 0) the allowance is of the size of the rounding and the meeting
    /// is kept. 1e7 along the axes the same corner's allowance spreads the plane by about 0.01,
    /// past the reach (twice the bare bound and the tolerance), and the meeting is declined, as
    /// [`corner_with_cylinders`] keeps a bound only within it. An allowance of zero would keep
    /// both.
    #[test]
    fn a_skewed_radical_plane_is_kept_near_and_declined_where_its_allowance_passes_the_reach() {
        let cylinder = |x: f64, axis: Vec3| Implicit::Cone {
            origin: Vec3::new(x, 0.0, 0.0),
            axis,
            radius: 2.0,
            tan_angle: 0.0,
        };
        let left = cylinder(-1.0, Vec3::Z);
        let right = cylinder(1.0, Vec3::new(0.0, 4.4e-16, 1.0));
        let radical = quadric::Radical::of(&left, &right).unwrap();
        assert!(radical.is_skewed());
        let tolerance = 1e-6;
        let corner = |z0: f64| {
            let raw = Vec3::new(1.0, 0.0, 1.0);
            let plane = Tangent {
                point: Vec3::new(0.0, 0.0, z0),
                normal: raw.unitize().unwrap(),
                raw,
            };
            let p = Vec3::new(0.0, sqrt(3.0), z0);
            let half = radical.allowance(Dv::constant(p), tolerance).unwrap();
            (
                corner_with_cylinders(p, plane, &radical, &left, tolerance),
                half,
            )
        };
        let (near, half) = corner(0.0);
        assert!(half < 1e-12, "near: allowance {half}");
        match near {
            CornerMeeting::Within(r) => assert!(r < tolerance, "near: {r}"),
            other => panic!("near: {other:?}"),
        }
        let (far, half) = corner(1e7);
        assert!(half > 1e-3, "far: allowance {half}");
        assert_eq!(far, CornerMeeting::Uncertified, "far");
    }

    /// (solidcraft#29697) A hole r 2.4 whose wall stops 1e-5 short of a part's side r 20, about
    /// axes a rounding apart, and the raised top z = 76, from the rims' shared vertex: the
    /// top's line on the radical plane, at `(x² + 20² − 2.4²) / 2x` from the part's axis,
    /// passes the hole's wall by 1.14e-5, so within a ball about the vertex that holds the
    /// part many times over (it is 78 across) the three share no point. Not where the walls
    /// touch, nor 1e7 along the axes, where the rounding is worth more than the gap; and a
    /// plane on one axis exactly has its answer from [`corner_with_cylinders`]. The same for a
    /// cone and a cylinder about lines a rounding apart, met on z = 0, and a plane 2 clear of
    /// the cylinder.
    #[test]
    fn walls_a_rounding_off_parallel_that_miss_a_corner_miss_it_within_a_ball() {
        let quadric = |x: f64, axis: Vec3, radius: f64, tan_angle: f64| Implicit::Cone {
            origin: Vec3::new(x, 0.0, 0.0),
            axis,
            radius,
            tan_angle,
        };
        let flat = |point: Vec3, raw: Vec3| Tangent {
            point,
            normal: raw,
            raw,
        };
        let tolerance = 1e-5;
        let below_one = Vec3::new(0.0, 0.0, 1.0 - 0.5 * f64::EPSILON);
        let tilted = Vec3::new(4.4e-16, 0.0, 1.0);
        let missed = |x: f64, axis: Vec3, z: f64| {
            let hole = quadric(x, Vec3::Z, 2.4, 0.0);
            let radical = quadric::Radical::of(&hole, &quadric(0.0, axis, 20.0, 0.0)).unwrap();
            let p = Vec3::new(19.9999975, 0.0, z);
            let top = flat(Vec3::new(0.0, 0.0, z + 16.0), Vec3::Z);
            (
                corner_with_cylinders(p, top, &radical, &hole, tolerance),
                corner_missed_near(p, top, &radical, &hole, tolerance),
            )
        };
        for axis in [below_one, -below_one, tilted] {
            let (met, ball) = missed(17.59999, axis, 60.0);
            assert_eq!(met, CornerMeeting::Uncertified, "{axis:?}");
            let ball = ball.unwrap();
            assert_eq!(ball.pivot, Vec3::new(19.9999975, 0.0, 60.0));
            assert!((1e3..1e6).contains(&ball.radius), "{axis:?}: {ball:?}");
            assert_eq!(missed(17.6, axis, 60.0).1, None, "touching, {axis:?}");
            assert_eq!(missed(17.59999, axis, 1e7).1, None, "far, {axis:?}");
        }
        assert_eq!(
            missed(17.59999, Vec3::Z, 60.0),
            (CornerMeeting::Nowhere, None)
        );

        let bore = quadric(0.0, tilted, 3.0, 0.0);
        let radical = quadric::Radical::of(&quadric(0.0, Vec3::Z, 3.0, 1.0), &bore).unwrap();
        assert!(radical.is_skewed());
        let near = |x: f64| {
            let side = flat(Vec3::new(x, 0.0, 0.0), Vec3::X);
            corner_missed_near(Vec3::new(3.0, 0.0, 0.0), side, &radical, &bore, tolerance)
        };
        assert!(near(5.0).unwrap().radius > 1e3);
        assert_eq!(near(2.0), None, "it meets the bore at y = ±√5");
    }

    /// A round tangent to a bore, both moved out along their normals (a shell's outside
    /// wall, #17158), stays tangent to it along a line, where the three-equation
    /// certificate proves nothing (the two gradients are parallel). Their radical plane
    /// holds the meeting: at a corner with a raised floor it is where the floor's line on
    /// that plane touches the bore, and in the edge's normal section the tangent line's
    /// point, each within the rounding of a double root.
    #[test]
    fn a_round_tangent_to_a_bore_meets_it_and_a_plane_where_they_touch() {
        let k = Kernel::default();
        let cylinder = |x: f64, axis: Vec3, radius: f64| Implicit::Cone {
            origin: Vec3::new(x, 0.0, 0.0),
            axis,
            radius,
            tan_angle: 0.0,
        };
        // a bore of radius 12 and a round of radius 3.5 outside it: they touch on x = 12, y = 0
        let bore = cylinder(0.0, Vec3::Z, 12.0);
        let round = cylinder(15.5, -Vec3::Z, 3.5);
        let floor = Tangent {
            point: Vec3::new(0.0, 0.0, 2.0),
            normal: Vec3::Z,
            raw: Vec3::Z,
        };
        let p = Vec3::new(12.5, 0.25, 0.0);
        let section = quadric::Section::corner(p, floor.point, floor.raw);
        assert!(
            quadric::meet(&k, &bore, &round, section, section, Ivl::from(0.0))
                .unwrap()
                .is_none()
        );
        let radical = quadric::Radical::of(&bore, &round).unwrap();
        // the corner meets at (12, 0, 2)
        let corner = sqrt(0.5 * 0.5 + 0.25 * 0.25 + 2.0 * 2.0);
        match corner_with_cylinders(p, floor, &radical, &bore, 1e-6) {
            CornerMeeting::Within(r) => assert!(corner <= r && r < corner + 1e-6, "{r}"),
            other => panic!("{other:?}"),
        }
        // A plane within the tangency tolerance of their radical plane still meets it on a
        // line: cylinders on Z about (∓1, 0, 0) widened from 1.9 to 2 (radical plane
        // x = 0), and the plane x + 0.0001 z = 0 moved to 0.0001, meet at (0, √3, 1),
        // over 1 from the old vertex (0, √2.61, 0).
        let left = cylinder(-1.0, Vec3::Z, 2.0);
        let right = cylinder(1.0, Vec3::Z, 2.0);
        let raw = Vec3::new(1.0, 0.0, 1e-4);
        let leaning = Tangent {
            point: Vec3::new(1e-4, 0.0, 0.0),
            normal: raw.unitize().unwrap(),
            raw,
        };
        let apart = quadric::Radical::of(&left, &right).unwrap();
        let old = Vec3::new(0.0, sqrt(1.9 * 1.9 - 1.0), 0.0);
        let far = (Vec3::new(0.0, sqrt(3.0), 1.0) - old).length();
        match corner_with_cylinders(old, leaning, &apart, &left, 1e-6) {
            CornerMeeting::Within(r) => assert!(far - 1e-9 <= r && r < far + 1e-6, "{r}"),
            other => panic!("{other:?}"),
        }
        // the edge's normal section at (12.5, 0.25, 1) across the axis meets at (12, 0, 1)
        let edge = (
            Dv::constant(Vec3::new(12.5, 0.25, 1.0)),
            Dv::constant(Vec3::Z),
        );
        let trace = |p: Dv, t: Dv| {
            let (nu, h) = radical.over(p);
            section_trace(p, t, nu, h)
        };
        let along = sqrt(0.5 * 0.5 + 0.25 * 0.25);
        match trace_quadric_piece(edge, edge, Ivl::from(0.0), &trace, &bore, 1e-6) {
            PieceBound::Value { upper, .. } => {
                assert!(along <= upper && upper < along + 1e-6, "{upper}");
            }
            other => panic!("{other:?}"),
        }
        // a cone, or an axis tilted past the rounding of a unit vector (1.44e-13, 1e-9), is
        // left to the certificate
        for tilt in [1.44e-13, 1e-9] {
            let tilted = cylinder(15.5, Vec3::new(tilt, 0.0, 1.0), 3.5);
            assert!(quadric::Radical::of(&bore, &tilted).is_none(), "{tilt}");
        }
        // (solidcraft#29695) the round's axis a rounding off the bore's, as an
        // offset's stored axis is (an ulp along, or a few in the 16th digit across): one
        // direction, the plane built on the bore's with the difference allowed for, and the
        // same meetings as on one axis exactly, within the rounding of a double root
        for axis in [
            Vec3::new(0.0, 0.0, 1.0 + f64::EPSILON),
            Vec3::new(4.4e-16, -3.3e-16, -1.0),
        ] {
            let skewed = cylinder(15.5, axis, 3.5);
            let radical = quadric::Radical::of(&bore, &skewed).unwrap();
            assert!(radical.is_skewed(), "{axis:?}");
            match corner_with_cylinders(p, floor, &radical, &bore, 1e-6) {
                CornerMeeting::Within(r) => assert!(corner <= r && r < corner + 1e-6, "{r}"),
                other => panic!("{axis:?}: {other:?}"),
            }
            match radical_plane_piece(edge, edge, Ivl::from(0.0), &radical, 1e-6) {
                PieceBound::Value { upper, .. } => {
                    assert!(along <= upper && upper < along + 1e-6, "{axis:?}: {upper}");
                }
                other => panic!("{axis:?}: {other:?}"),
            }
        }
        let cone = Implicit::Cone {
            origin: Vec3::new(15.5, 0.0, 0.0),
            axis: Vec3::Z,
            radius: 3.5,
            tan_angle: 0.1,
        };
        assert!(quadric::Radical::of(&bore, &cone).is_none());
    }

    /// Subtract the cone polynomials with dyadic inputs. Deliberately use a
    /// non-unit axis to distinguish v.v - (a.v)² from |v - a(a.v)|²:
    /// for a=(1/2,1/2,1/2), w=(2,0,0), r₁=3, r₂=4 and t=-s=1/4,
    /// Q_b(v)-Q_a(v) = -19x/16 + 45y/16 + 45z/16 - 97/16.
    #[test]
    fn opposite_slope_radical_plane_matches_cone_polynomial() {
        let axis = Vec3::new(0.5, 0.5, 0.5);
        let a = Implicit::Cone {
            origin: Vec3::ZERO,
            axis,
            radius: 3.0,
            tan_angle: 0.25,
        };
        let b = Implicit::Cone {
            origin: Vec3::new(2.0, 0.0, 0.0),
            axis,
            radius: 4.0,
            tan_angle: -0.25,
        };
        // On x(s)=(1+s, 2+2s, 3-s), z_a=3+s and z_b=2+s.
        // Substitution into v.v-z²-(r+t*z)² gives the dyadic coefficients
        // below, independently of the projected form used by along_line.
        let line = Trace {
            x0: Dv::constant(Vec3::new(1.0, 2.0, 3.0)),
            u: Dv::constant(Vec3::new(1.0, 2.0, -1.0)),
            foot2: Di::constant(0.0),
        };
        for (cone, expected_b, expected_c) in [(&a, -3.875, -9.0625), (&b, -2.25, -2.25)] {
            let polynomial = along_line(cone, &line).unwrap();
            for (actual, expected) in [
                (polynomial.a.v, 4.9375),
                (polynomial.b.v, expected_b),
                (polynomial.c.v, expected_c),
            ] {
                assert!(actual.lo <= expected && expected <= actual.hi, "{actual:?}");
                assert!(actual.hi - actual.lo < 1e-12, "{actual:?}");
            }
            for s in [-2.0, -0.5, 0.0, 1.0, 3.0] {
                let parameter = Di::constant(s);
                let actual =
                    ((polynomial.a * parameter + polynomial.b) * parameter + polynomial.c).v;
                let point = [1.0 + s, 2.0 + 2.0 * s, 3.0 - s].map(Ivl::from);
                let (evaluated, _) = quadric::value_and_gradient(cone, point).unwrap();
                let expected = (4.9375 * s + expected_b) * s + expected_c;
                for enclosure in [actual, evaluated] {
                    assert!(
                        enclosure.lo <= expected && expected <= enclosure.hi,
                        "s={s}: {enclosure:?} versus {expected}"
                    );
                    assert!(enclosure.hi - enclosure.lo < 1e-10, "{enclosure:?}");
                }
            }
        }
        let radical = quadric::Radical::of(&a, &b).unwrap();
        let (normal, height) = radical.over(Dv::constant(Vec3::ZERO));
        for (actual, expected) in [
            (normal.x.v, 19.0 / 32.0),
            (normal.y.v, -45.0 / 32.0),
            (normal.z.v, -45.0 / 32.0),
            (height.v, -97.0 / 32.0),
        ] {
            assert!(actual.lo <= expected && expected <= actual.hi, "{actual:?}");
            assert!(actual.hi - actual.lo < 1e-12, "{actual:?}");
        }
    }

    /// The R5 rounds of a 10 mm S-bend draft to opposite slopes. At height
    /// z their radii are 5 + t*z and 5 - t*z, so they remain externally
    /// tangent at (5 + t*z, 0, z). The singular quadric system must instead
    /// use its radical plane, for both the edge and its cap corners.
    #[test]
    fn opposite_slope_tangent_rounds_have_certified_draft_reach() {
        for t in [0.125, det::tan(crate::math::PI / 180.0)] {
            let a = Implicit::Cone {
                origin: Vec3::ZERO,
                axis: Vec3::Z,
                radius: 5.0,
                tan_angle: t,
            };
            for axis in [Vec3::Z, -Vec3::Z] {
                let b = Implicit::Cone {
                    origin: Vec3::new(10.0, 0.0, 0.0),
                    axis,
                    radius: 5.0,
                    tan_angle: if axis == Vec3::Z { -t } else { t },
                };
                for (a, b) in [(&a, &b), (&b, &a)] {
                    let radical = quadric::Radical::of(a, b).unwrap();
                    let trace = |p: Dv, tangent: Dv| {
                        let (normal, height) = radical.over(p);
                        section_trace(p, tangent, normal, height)
                    };
                    for z in [0.0, 2.0, 10.0] {
                        let edge = (Dv::constant(Vec3::new(5.0, 0.0, z)), Dv::constant(Vec3::Z));
                        let expected = t * z;
                        match trace_quadric_piece(
                            edge,
                            edge,
                            Ivl::from(0.0),
                            &trace,
                            radical.quadric(),
                            1e-6,
                        ) {
                            PieceBound::Value { upper, .. } => assert!(
                                expected <= upper && upper < expected + 1e-6,
                                "{upper} versus {expected}"
                            ),
                            other => panic!("{other:?}"),
                        }
                    }
                    let cap = Tangent {
                        point: Vec3::new(0.0, 0.0, 10.0),
                        normal: Vec3::Z,
                        raw: Vec3::Z,
                    };
                    let expected = sqrt(100.0 + 100.0 * t * t);
                    match corner_with_cylinders(
                        Vec3::new(5.0, 0.0, 0.0),
                        cap,
                        &radical,
                        radical.quadric(),
                        1e-6,
                    ) {
                        CornerMeeting::Within(r) => {
                            assert!(expected <= r && r < expected + 1e-6, "{r}");
                        }
                        other => panic!("{other:?}"),
                    }
                }
            }
        }
    }

    /// A pin of radius 5 on Z with a ball end of radius 5 at z = 10 (solidcore#3480): the ball
    /// is tangent to the pin's side along the circle r 5, z = 10. Moved out to 5.5 it meets the
    /// side on the two circles z = 10 ± h, h = √(5.5² − 25) = √5.25, which the three-equation
    /// certificate cannot reach from the tangent edge; their planes hold them. In the edge's
    /// normal section at (5, 0, 10) either meeting is (5, 0, 10 ± h), h away, and so is the
    /// corner with the plane y = 0 there. Kept and tangent, the ball and the side meet on
    /// z = 10, where the plane y = 0.5 crosses the side at x = √24.75. A ball moved to touch
    /// or miss the side, or off its axis line, is left to the certificate.
    #[test]
    fn a_ball_end_moved_off_its_pin_meets_it_on_two_circles() {
        let k = Kernel::default();
        let side = Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius: 5.0,
            tan_angle: 0.0,
        };
        let ball = |centre: Vec3, radius: f64| Implicit::Sphere { centre, radius };
        let moved = ball(Vec3::new(0.0, 0.0, 10.0), 5.5);
        let h = sqrt(5.25);
        let p = Vec3::new(5.0, 0.0, 10.0);
        let section = quadric::Section::corner(p, Vec3::ZERO, Vec3::Y);
        assert!(
            quadric::meet(&k, &side, &moved, section, section, Ivl::from(0.0))
                .unwrap()
                .is_none()
        );
        for (a, b) in [(&side, &moved), (&moved, &side)] {
            let planes = quadric::Radical::planes(a, b, false).unwrap();
            assert_eq!(planes.len(), 2);
            assert!(planes.iter().all(quadric::Radical::crosses));
            let edge = (Dv::constant(p), Dv::constant(Vec3::Y));
            match radical_piece(edge, edge, Ivl::from(0.0), &planes, 1e-6) {
                PieceBound::Value { upper, .. } => {
                    assert!(h <= upper && upper < h + 1e-6, "{upper}");
                }
                other => panic!("{other:?}"),
            }
            let cut = Tangent {
                point: Vec3::ZERO,
                normal: Vec3::Y,
                raw: Vec3::Y,
            };
            let corner = planes
                .iter()
                .map(|r| corner_with_cylinders(p, cut, r, r.quadric(), 1e-6))
                .fold(CornerMeeting::Nowhere, CornerMeeting::either);
            match corner {
                CornerMeeting::Within(r) => assert!(h <= r && r < h + 1e-6, "{r}"),
                other => panic!("{other:?}"),
            }
        }
        // kept and tangent: their edge, the circle z = 10
        let tangent = ball(Vec3::new(0.0, 0.0, 10.0), 5.0);
        assert!(quadric::Radical::planes(&side, &tangent, false).is_none());
        let planes = quadric::Radical::planes(&side, &tangent, true).unwrap();
        assert_eq!(planes.len(), 1);
        assert!(!planes[0].crosses());
        let leaning = Tangent {
            point: Vec3::new(0.0, 0.5, 0.0),
            normal: Vec3::Y,
            raw: Vec3::Y,
        };
        let short = 5.0 - sqrt(24.75);
        let far = sqrt(short * short + 0.25);
        match corner_with_cylinders(p, leaning, &planes[0], planes[0].quadric(), 1e-6) {
            CornerMeeting::Within(r) => assert!(far - 1e-9 <= r && r < far + 1e-6, "{r}"),
            other => panic!("{other:?}"),
        }
        // a ball that misses the side, or off its axis line
        assert!(
            quadric::Radical::planes(&side, &ball(Vec3::new(0.0, 0.0, 10.0), 4.5), true).is_none()
        );
        let off = ball(Vec3::new(0.0, 1e-3, 10.0), 5.5);
        assert!(quadric::Radical::planes(&side, &off, false).is_none());
    }

    /// A countersink's 45° cone (r 4 at z = 1.5 to r 2 at z = 3.5, `r = 5.5 − z`) moved 2
    /// off the material is `r = 5.5 − 2√2 − z`, its apex at z = 2.67, below the hole's edge
    /// (r 2, z 3.5). In the edge's normal section it meets the hole r 2 at z = 3.5 − 2√2,
    /// 2√2 below the edge. Newton from the edge converges on the other nappe (r = −2 at
    /// z = 7.5 − 2√2) and is refused; the cone and the cylinder on one axis line meet on the
    /// plane z = 3.5 − 2√2, where the cone's radius is the hole's, either way round. A
    /// cylinder a little off the cone's axis line, or a cylinder of radius zero, is left to the
    /// certificate.
    #[test]
    fn a_countersinks_cone_meets_its_hole_past_its_apex_in_closed_form() {
        let k = Kernel::default();
        let root = sqrt(2.0);
        let cylinder = |origin: Vec3, axis: Vec3, radius: f64| Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle: 0.0,
        };
        let hole = cylinder(Vec3::new(0.0, 0.0, -5.0), Vec3::Z, 2.0);
        let cone = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::Z,
            radius: 5.5 - 2.0 * root,
            tan_angle: -1.0,
        };
        let edge = (
            Dv::constant(Vec3::new(2.0, 0.0, 3.5)),
            Dv::constant(Vec3::Y),
        );
        let section = quadric::Section::edge(edge);
        assert!(
            quadric::meet(&k, &cone, &hole, section, section, Ivl::from(0.0))
                .unwrap()
                .is_none()
        );
        let far = 2.0 * root;
        // the hole's axis stored either way along the line, in either argument order: the
        // plane follows the cone's own axis
        let reversed = cylinder(Vec3::new(0.0, 0.0, -5.0), -Vec3::Z, 2.0);
        for (a, c, on) in [
            (&cone, &hole, &hole),
            (&hole, &cone, &hole),
            (&cone, &reversed, &reversed),
            (&reversed, &cone, &reversed),
        ] {
            let radical = quadric::Radical::of(a, c).unwrap();
            assert_eq!(radical.quadric(), on);
            let trace = |p: Dv, t: Dv| {
                let (nu, h) = radical.over(p);
                section_trace(p, t, nu, h)
            };
            match trace_quadric_piece(edge, edge, Ivl::from(0.0), &trace, on, 1e-6) {
                PieceBound::Value { upper, .. } => {
                    assert!(far <= upper && upper < far + 1e-9, "{upper}");
                }
                other => panic!("{other:?}"),
            }
        }
        // the axis lines one only within rounding, as a boolean leaves them: the plane holds
        // the meeting with an allowance far below any tolerance
        let tilted = Vec3::new(0.0, 2.0 * f64::EPSILON, 1.0);
        for (origin, axis) in [
            (Vec3::new(1e-15, -2e-15, -5.0), Vec3::Z),
            (Vec3::new(1e-15, -2e-15, -5.0), tilted),
            (Vec3::new(0.0, 0.0, -5.0), -tilted),
        ] {
            let near = cylinder(origin, axis, 2.0);
            for (a, c) in [(&cone, &near), (&near, &cone)] {
                let radical = quadric::Radical::of(a, c).unwrap();
                assert!(radical.is_skewed());
                let half = radical.allowance(edge.0, 2.0 * far).unwrap();
                assert!(0.0 < half && half < 1e-12, "{half}");
                match radical_plane_piece(edge, edge, Ivl::from(0.0), &radical, 1e-6) {
                    PieceBound::Value { upper, .. } => {
                        assert!(far - 1e-12 <= upper && upper < far + 1e-6, "{upper}");
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
        // the allowance covers a point of both surfaces: the hole's axis line 1e-10 off along
        // x, at the point of the hole farthest along x the cone's height is off by as much
        let near = cylinder(Vec3::new(1e-10, 0.0, -5.0), Vec3::Z, 2.0);
        let radical = quadric::Radical::of(&cone, &near).unwrap();
        let met = Vec3::new(2.0 + 1e-10, 0.0, 5.5 - 2.0 * root - (2.0 + 1e-10));
        let (_, height) = radical.over(Dv::constant(met));
        let half = radical.allowance(Dv::constant(met), 0.0).unwrap();
        assert!(height.v.mag() > 9e-11 && height.v.mag() <= half + 1e-15);
        // the same for a tilt, 1e-10 about the cone's origin, more than a unit vector's rounding
        let lean = Vec3::new(1e-10, 0.0, 1.0);
        let near = cylinder(Vec3::ZERO, lean, 2.0);
        let radical = quadric::Radical::of(&cone, &near).unwrap();
        let z = 3.5 - 2.0 * root;
        let met = Vec3::new(2.0 + 1e-10 * z, 0.0, z - 1e-10 * z);
        let (_, height) = radical.over(Dv::constant(met));
        let half = radical.allowance(Dv::constant(met), 0.0).unwrap();
        assert!(height.v.mag() > 6e-11 && height.v.mag() <= half + 1e-15);
        for off in [
            cylinder(Vec3::new(1e-3, 0.0, -5.0), Vec3::Z, 2.0),
            cylinder(Vec3::ZERO, Vec3::new(1e-6, 0.0, 1.0), 2.0),
        ] {
            assert!(quadric::Radical::of(&cone, &off).is_none());
        }
        let line = cylinder(Vec3::new(0.0, 0.0, -5.0), Vec3::Z, 0.0);
        assert!(quadric::Radical::of(&cone, &line).is_none());
    }

    #[test]
    fn a_rotated_quadric_corner_far_from_the_origin_keeps_its_distance_enclosure() {
        let k = Kernel::default();
        let axis = Vec3::new(1.0, 2.0, 3.0).unitize().unwrap();
        let radial = axis.cross(Vec3::X).unitize().unwrap();
        let normal = axis.cross(radial);
        let centre = Vec3::new(10000.0, -20000.0, 30000.0);
        let p = centre + radial + axis * sqrt(8.0);
        let cone = Implicit::Cone {
            origin: centre,
            axis,
            radius: 1.0,
            tan_angle: 0.05,
        };
        let sphere = Implicit::Sphere {
            centre,
            radius: 3.0,
        };
        let section = quadric::Section::corner(p, centre, normal);
        let meeting = quadric::meet(&k, &cone, &sphere, section, section, Ivl::from(0.0))
            .unwrap()
            .unwrap();
        let z = (-0.05 + sqrt(8.0 + 9.0 * 0.05 * 0.05)) / (1.0 + 0.05 * 0.05);
        let dr = 0.05 * z;
        let dz = z - sqrt(8.0);
        let expected = sqrt(dr * dr + dz * dz);
        // The translated input point and rotated frame carry rounding at 30,000 units.
        assert!(meeting.distance.lo <= expected + 1e-8);
        assert!(meeting.distance.hi >= expected - 1e-8);
        assert!(meeting.distance.hi - meeting.distance.lo < 1e-8);
        assert!(meeting.transverse);
    }

    /// Two quadrics that are parallel surfaces are decided from the quadrics, as two planes
    /// are: spheres about one centre, and cones or cylinders about one axis at one angle
    /// (either axis sense, the origin anywhere along it), are one
    /// surface within the tolerance of each other, apart beyond it, with the axis's or
    /// centre's offset counted on either side. A cone beside a cylinder on its
    /// axis (3 degrees, or 0.3, within the tangency tolerance), a tilted or shifted axis, or
    /// spheres about two centres are left to [`quadric::meet`].
    #[test]
    fn parallel_quadrics_are_one_or_apart() {
        let tol = 1e-3;
        let cone = |origin: Vec3, axis: Vec3, radius: f64, tan_angle: f64| Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        };
        let ball = |centre: Vec3, radius: f64| Implicit::Sphere { centre, radius };
        let on_z = |z: f64| Vec3::new(0.0, 0.0, z);
        let pair = |a: &Implicit, b: &Implicit| (quadric_pair(a, b, tol), quadric_pair(b, a, tol));
        let both = |p: Option<PlanePair>| (p, p);
        let r50 = cone(Vec3::ZERO, Vec3::Z, 50.0, 0.0);
        // a split cylinder's half moved out 4, and the moved half against itself
        assert_eq!(
            pair(&r50, &cone(Vec3::ZERO, Vec3::Z, 54.0, 0.0)),
            both(Some(PlanePair::Apart))
        );
        assert_eq!(
            pair(&r50, &cone(on_z(100.0), -Vec3::Z, 54.0, 0.0)),
            both(Some(PlanePair::Apart))
        );
        assert_eq!(
            pair(&r50, &cone(on_z(7.0), Vec3::Z, 50.0 + 1e-4, 0.0)),
            both(Some(PlanePair::One))
        );
        // an axis e off within the tolerance: one where |gap| + e is within it, apart where
        // |gap| exceeds it by more than e, else left to the proof
        let off = |e: f64, r: f64| cone(Vec3::new(e, 0.0, 0.0), Vec3::Z, r, 0.0);
        assert_eq!(pair(&r50, &off(0.0, 50.0015)), both(Some(PlanePair::Apart)));
        assert_eq!(pair(&r50, &off(8e-4, 50.0015)), both(None));
        assert_eq!(pair(&r50, &off(8e-4, 50.0005)), both(None));
        assert_eq!(pair(&r50, &off(1e-4, 50.0001)), both(Some(PlanePair::One)));
        assert_eq!(pair(&r50, &off(8e-4, 54.0)), both(Some(PlanePair::Apart)));
        // an axis a rounding off (1.44e-13 rad), or a slope: no longer one axis or one slope
        let rounded = Vec3::new(1.44e-13, 0.0, 1.0);
        assert_eq!(
            pair(&r50, &cone(Vec3::ZERO, rounded, 54.0, 0.0)),
            both(None)
        );
        assert_eq!(
            pair(&r50, &cone(Vec3::ZERO, Vec3::Z, 54.0, 1e-15)),
            both(None)
        );
        // far along the axis the radial gap's rounding is enclosed: radii 2^40 apart at
        // heights 2^40 apart, a slope just over 1, leave a gap below a rounding of either
        let (t, z) = (
            1.0 + det::powi(2.0_f64, -27),
            det::powi(2.0_f64, 40) + det::powi(2.0_f64, 13),
        );
        let near = cone(
            on_z(z),
            Vec3::Z,
            det::powi(2.0_f64, 40) + det::powi(2.0_f64, 14) + 1.0,
            t,
        );
        assert_ne!(
            quadric_pair(&cone(Vec3::ZERO, Vec3::Z, 1.0, t), &near, 1e-6),
            Some(PlanePair::One)
        );
        // a cone offset 4 along its normals, and the cone itself from another origin and sense
        let t = 0.1;
        let slope = sqrt(1.0 + t * t);
        let c10 = cone(Vec3::ZERO, Vec3::Z, 10.0, t);
        assert_eq!(
            pair(&c10, &cone(Vec3::ZERO, Vec3::Z, 10.0 + 4.0 * slope, t)),
            both(Some(PlanePair::Apart))
        );
        assert_eq!(
            pair(&c10, &cone(on_z(5.0), Vec3::Z, 10.5, t)),
            both(Some(PlanePair::One))
        );
        assert_eq!(
            pair(&c10, &cone(on_z(5.0), -Vec3::Z, 10.5, -t)),
            both(Some(PlanePair::One))
        );
        assert_eq!(pair(&c10, &cone(on_z(5.0), -Vec3::Z, 10.5, t)), both(None));
        // a drafted half beside the half not drafted, a tilted and a shifted axis
        let r10 = cone(Vec3::ZERO, Vec3::Z, 10.0, 0.0);
        for degrees in [3.0_f64, 0.3] {
            let drafted = cone(on_z(10.0), Vec3::Z, 10.0, -det::tan(degrees.to_radians()));
            assert_eq!(pair(&r10, &drafted), both(None), "{degrees}");
        }
        let tilted = Vec3::new(
            det::sin((0.3_f64).to_radians()),
            0.0,
            det::cos((0.3_f64).to_radians()),
        );
        assert_eq!(pair(&r50, &cone(Vec3::ZERO, tilted, 54.0, 0.0)), both(None));
        assert_eq!(
            pair(&r50, &cone(Vec3::new(0.01, 0.0, 0.0), Vec3::Z, 54.0, 0.0)),
            both(None)
        );
        // a sphere's cap moved out 4, the cap against itself, and two centres
        let b50 = ball(Vec3::ZERO, 50.0);
        assert_eq!(
            pair(&b50, &ball(Vec3::ZERO, 54.0)),
            both(Some(PlanePair::Apart))
        );
        assert_eq!(
            pair(&b50, &ball(Vec3::new(0.0, 1e-4, 0.0), 50.0)),
            both(Some(PlanePair::One))
        );
        assert_eq!(
            pair(&b50, &ball(on_z(8e-4), 54.0)),
            both(Some(PlanePair::Apart))
        );
        assert_eq!(pair(&b50, &ball(on_z(8e-4), 50.0015)), both(None));
        assert_eq!(pair(&b50, &ball(on_z(0.01), 54.0)), both(None));
        assert_eq!(pair(&b50, &r50), both(None));
    }

    /// Cones a few roundings off one axis or one slope (#13722: SolidCraft's offset of a split
    /// cylinder's band, axis `(2.3245e-16, 1.6354e-16, 1)`, and of a cone isogrid's, slope
    /// −0.22499999999999998 against −0.22499999999999995) are one surface or apart within a
    /// ball reaching the face and running far past any body. Cones a real angle off (an axis
    /// turned 0.3 degrees, a half drafted 0.3 degrees, moved or not) are left to the proof,
    /// and so is a pair whose ball does not reach the face. An axis a rounding short of unit
    /// length is one surface only clear of its cone's apex. Exactly parallel cones keep
    /// [`quadric_pair`]'s decision, which holds everywhere.
    #[test]
    #[allow(clippy::too_many_lines)] // one case per line
    fn near_parallel_cones_are_one_or_apart_within_a_ball() {
        let tol = 1e-6;
        let cone = |origin: Vec3, axis: Vec3, radius: f64, tan_angle: f64| Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        };
        let at = Vec3::new(50.0, 0.0, 50.0);
        let both = |a: &Implicit, b: &Implicit| {
            [
                parallel_quadrics(a, b, tol, Some(at)),
                parallel_quadrics(b, a, tol, Some(at)),
            ]
        };
        // decided `want` both ways round, within a ball of at least `radius`
        let decided = |found: [Option<(PlanePair, Option<Horizon>)>; 2], want, radius: f64| {
            for f in found {
                let (pair, horizon) = f.unwrap();
                assert_eq!(pair, want);
                let horizon = horizon.unwrap();
                assert!(horizon.radius >= radius, "{horizon:?}");
            }
        };
        let sam = Vec3::new(2.3245e-16, 1.6354e-16, 1.0);
        let r50 = cone(Vec3::ZERO, Vec3::Z, 50.0, 0.0);
        let r54 = cone(Vec3::ZERO, Vec3::Z, 54.0, 0.0);
        // the moved band beside the kept one, and two moved pieces made apart
        decided(
            both(&r50, &cone(Vec3::ZERO, sam, 54.0, 0.0)),
            PlanePair::Apart,
            1e7,
        );
        decided(
            both(&r54, &cone(Vec3::ZERO, sam, 54.0, 0.0)),
            PlanePair::One,
            1e7,
        );
        // the isogrid's slopes: the cone 4 out along its normals beside the kept one
        let (kept, moved) = (-0.224_999_999_999_999_95, -0.224_999_999_999_999_98);
        let grid = cone(Vec3::ZERO, Vec3::Z, 30.0, kept);
        let out = cone(
            Vec3::ZERO,
            Vec3::Z,
            30.0 + 4.0 * sqrt(1.0 + moved * moved),
            moved,
        );
        decided(both(&grid, &out), PlanePair::Apart, 1e7);
        decided(
            both(&grid, &cone(Vec3::ZERO, Vec3::Z, 30.0, moved)),
            PlanePair::One,
            1e7,
        );
        // an axis a rounding short: apart over a wide ball; one surface beside a cylinder
        // widely, beside a cone (apex 30 / 0.225 = 133 below its origin) only clear of the apex
        let short = Vec3::new(0.0, 0.0, 1.0 - f64::EPSILON / 2.0);
        decided(
            both(&r50, &cone(Vec3::ZERO, short, 54.0, 0.0)),
            PlanePair::Apart,
            1e5,
        );
        decided(
            both(&r50, &cone(Vec3::ZERO, short, 50.0, 0.0)),
            PlanePair::One,
            1e4,
        );
        let near_apex = both(&grid, &cone(Vec3::ZERO, short, 30.0, kept));
        decided(near_apex, PlanePair::One, 50.0);
        for f in near_apex {
            assert!(f.unwrap().1.unwrap().radius < 134.0, "{f:?}");
        }
        // real angles: an axis turned 0.3 degrees, a half drafted 0.3 degrees, moved 4 or not
        let turned = Vec3::new(
            det::sin(0.3_f64.to_radians()),
            0.0,
            det::cos(0.3_f64.to_radians()),
        );
        assert_eq!(
            both(&r50, &cone(Vec3::ZERO, turned, 54.0, 0.0)),
            [None, None]
        );
        let draft = -(det::tan(0.3_f64.to_radians()));
        for radius in [50.0, 54.0] {
            let drafted = cone(Vec3::new(0.0, 0.0, 50.0), Vec3::Z, radius, draft);
            assert_eq!(both(&r50, &drafted), [None, None], "{radius}");
        }
        // an axis turned 1e-9: apart within a ball some hundreds across, which reaches the
        // face at `at` but not a face 1e4 along the axis
        let small = cone(Vec3::ZERO, Vec3::new(1e-9, 0.0, 1.0), 54.0, 0.0);
        let (pair, horizon) = parallel_quadrics(&r50, &small, tol, Some(at)).unwrap();
        assert_eq!(pair, PlanePair::Apart);
        assert!(
            (100.0..1e3).contains(&horizon.unwrap().radius),
            "{horizon:?}"
        );
        let far = Some(Vec3::new(50.0, 0.0, 1e4));
        assert_eq!(parallel_quadrics(&r50, &small, tol, far), None);
        assert_eq!(parallel_quadrics(&r50, &small, tol, None), None);
        // exactly parallel: `quadric_pair`'s decision, everywhere
        assert_eq!(
            parallel_quadrics(&r50, &r54, tol, Some(at)),
            Some((PlanePair::Apart, None))
        );
        // three quadrics, every two parallel: the kept band and two moved pieces
        let three = [r50, r54, cone(Vec3::ZERO, sam, 54.0, 0.0)];
        let near = every_two_parallel(&three, tol, at).unwrap();
        assert_eq!(near.len(), 4, "{near:?}");
        let crossing = [r50, r54, cone(Vec3::ZERO, turned, 54.0, 0.0)];
        assert_eq!(every_two_parallel(&crossing, tol, at), None);
    }

    /// The offset test's real angle (`solidcore-ops`, the upper band of a cylinder r 50 given
    /// its offset r 54 turned 0.3 degrees about the axis along (1, 2, 0) through the origin):
    /// the near-parallel path declines it both ways round, at the band's vertex on the split
    /// circle and anywhere along its height. What becomes of the pair after that is
    /// [`quadric::meet`]'s; this checks only the near-parallel path's boundary.
    #[test]
    fn a_band_turned_a_third_of_a_degree_is_not_near_parallel() {
        let tol = 1e-6;
        let (s, c) = det::sin_cos(0.3_f64.to_radians());
        let root5 = sqrt(5.0);
        // Z turned about (1, 2, 0) / √5: (k × Z) sin θ + Z cos θ, k × Z = (2, −1, 0) / √5
        let turned = Vec3::new(2.0 * s / root5, -s / root5, c);
        let cylinder = |axis: Vec3, radius: f64| Implicit::Cone {
            origin: Vec3::ZERO,
            axis,
            radius,
            tan_angle: 0.0,
        };
        let (kept, moved) = (cylinder(Vec3::Z, 50.0), cylinder(turned, 54.0));
        for z in [0.0, 50.0, 100.0] {
            let at = Vec3::new(50.0, 0.0, z);
            assert_eq!(near_parallel_cones(&kept, &moved, tol, at), None, "{z}");
            assert_eq!(near_parallel_cones(&moved, &kept, tol, at), None, "{z}");
        }
    }

    /// [`form_gap`] of a cylinder r 50 from z 0 to 100 as the kernel stores it (a rational
    /// form): positive and finite, the amount [`extension_within`] adds to the margin; far
    /// below a near-parallel ball's radius. The figure (MEASURED) is quoted there.
    #[test]
    fn a_cylinders_stored_form_lies_within_its_gap_of_its_implicit_surface() {
        use crate::primitive::api_primitives as ap;
        let k = Kernel::default();
        let cylinder =
            Surface::from(ap::create_cylinder_surface(&k, Point3::ZERO, 50.0, 100.0).unwrap());
        let gap = form_gap(&k, &cylinder).unwrap().unwrap();
        eprintln!("form_gap(cylinder r50 h100) = {gap:e}");
        assert!(gap > 0.0 && gap < 1e-4, "{gap}");
    }

    /// [`implicit::distance_bound`] near a cone's apex: with `|a|² = 1 + δ`, `δ < 0`, the
    /// cone has no point at heights where `|R| < √|δ| |s|`, so a form reaching that band about
    /// the apex (a pointed cone, r 30 at z 0 to its apex at z 100) has no bound (`None`),
    /// while with `δ` exactly 0 it has one, and a frustum clear of the apex (r 50 to r 30) has
    /// one with `δ < 0` too.
    #[test]
    fn a_cone_short_of_a_unit_axis_has_no_gap_bound_at_its_apex() {
        use crate::primitive::api_primitives as ap;
        let k = Kernel::default();
        let bound = |base: f64, top: f64, delta: [f64; 2]| {
            let cone =
                Surface::from(ap::create_cone_surface(&k, Point3::ZERO, base, top, 100.0).unwrap());
            let form = as_b_spline(&k, &cone).unwrap().unwrap();
            let equation = AnalyticSupport::of(&cone).unwrap().implicit();
            implicit::distance_bound(&form, &equation, delta).unwrap()
        };
        let short = -f64::EPSILON;
        assert!(bound(30.0, 0.0, [0.0, 0.0]).is_some());
        assert_eq!(bound(30.0, 0.0, [short, short]), None);
        assert_eq!(bound(30.0, 0.0, [short, 0.0]), None);
        assert!(bound(50.0, 30.0, [short, short]).is_some());
        // `δ > 0`: every height has a point
        assert!(bound(30.0, 0.0, [f64::EPSILON, f64::EPSILON]).is_some());
    }

    /// [`implicit::distance_bound`] with homogeneous points of tiny weight: a bilinear patch
    /// at x = 2 (a unit away from the unit cylinder about Z), every weight 1e-200. Its
    /// equation's coefficients, their rounding and the weight's square underflow to 0, so
    /// [`implicit::lies_on`]'s test passes on zeros; the bound refuses (`None`) instead of
    /// giving 0, and the same patch at weight 1 is refused as off the cylinder.
    #[test]
    fn tiny_weights_give_no_gap_bound() {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        // the patch made at weight 1 (the constructor refuses tiny weights), then every
        // homogeneous point `(P w, w)` scaled to weight `w`
        let patch = |w: f64| {
            let made = BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 1,
                control_points: &[
                    Point3::new(2.0, 0.0, 0.0),
                    Point3::new(2.0, 1.0, 0.0),
                    Point3::new(2.0, 0.0, 1.0),
                    Point3::new(2.0, 1.0, 1.0),
                ],
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 2],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&[1.0; 4]),
                uv_domain: None,
            })
            .unwrap();
            let mut nurb = made.gw_nurb().unwrap().clone();
            let net: Vec<Vec<CPoint>> = nurb
                .cpts()
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|c| {
                            let weight = if c.w == NOW { 1.0 } else { c.w };
                            let scale = w / weight;
                            CPoint {
                                x: c.x * scale,
                                y: c.y * scale,
                                z: c.z * scale,
                                w,
                            }
                        })
                        .collect()
                })
                .collect();
            let (u, v) = (nurb.u_knots().to_vec(), nurb.v_knots().to_vec());
            nurb.set_cpts_and_knots(net, u, v).unwrap();
            let scaled = BSplineSurface::from_nurb(nurb, false);
            // the premise: the stored weights are `w`
            for c in scaled.gw_nurb().unwrap().rows().flatten() {
                assert_eq!(c.w.to_bits(), w.to_bits(), "{c:?}");
            }
            scaled
        };
        let cylinder = Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius: 1.0,
            tan_angle: 0.0,
        };
        assert_eq!(
            implicit::distance_bound(&patch(1e-200), &cylinder, [0.0, 0.0]).unwrap(),
            None
        );
        assert_eq!(
            implicit::distance_bound(&patch(1.0), &cylinder, [0.0, 0.0]).unwrap(),
            None
        );
    }

    /// [`extension_within`] holds the face's surface as the executive extends it, corners
    /// included: the box's top (z = 3, x 0 to 1, y 0 to 2) with a margin of 1 is extended on
    /// every side, so its corners move 1 along both sides at once, to (2, 3, 3) and the
    /// like, √1.5² + 2² = 2.5 from the face's centre, past the face's box's farthest corner
    /// plus the margin (√1.25 + 1 ≈ 2.118). The bound covers every corner of the extension,
    /// evaluated on the surface.
    #[test]
    fn a_faces_extension_is_held_at_its_corners() {
        let mut k = Kernel::default();
        let (b, _) = box_faceuses(&mut k, false);
        let (top, _) = box_face(&b, Vec3::Z);
        let found = LocalReach {
            reach: 1.0,
            ..LocalReach::default()
        };
        let within = extension_within(&k, &b, top, &[], &found, b.tolerance(), true)
            .unwrap()
            .unwrap();
        let centre = Vec3::new(0.5, 1.0, 3.0);
        let surface = b.face(top).unwrap().surface.as_ref().unwrap();
        let extension = extended_by_margin(&k, surface, 1.0).unwrap();
        let d = extension.natural_uv_domain_with_nurb(&k).unwrap();
        let mut farthest = 0.0_f64;
        for u in [d.min.x, d.max.x] {
            for v in [d.min.y, d.max.y] {
                let p = extension.evaluate_point(&k, Point2::new(u, v)).unwrap();
                farthest = farthest.max((p - centre).length());
            }
        }
        // the extension reaches a corner 2.5 away, past a scalar margin's 2.118: the face's
        // net box's farthest corner plus the margin
        assert!(farthest >= 2.5 - 1e-9, "{farthest}");
        let domain = crate::topology::face::p2::uv_domain(&b, top).unwrap();
        let bx = surface
            .calculate_bounding_box(&k, &domain, [true, false, false], false)
            .unwrap()
            .normal_box
            .unwrap();
        let reach = |lo: f64, hi: f64, c: f64| (lo - c).abs().max((hi - c).abs());
        let scalar = Vec3::new(
            reach(bx.min.x, bx.max.x, centre.x),
            reach(bx.min.y, bx.max.y, centre.y),
            reach(bx.min.z, bx.max.z, centre.z),
        )
        .length()
            + 1.0;
        assert!(scalar < farthest, "{scalar} vs {farthest}");
        assert!(
            within(centre) >= farthest,
            "{} < {farthest}",
            within(centre)
        );
    }

    /// #22808: `(Exact::Plane, Exact::Net)` edge bounds are cached in [`EdgeBounds`] across
    /// both faces of a shared edge and converge in far fewer pieces via linear-predictor
    /// Krawczyk (no `MAX_INTERVALS` explosion on a vertically moved plane meeting a curved
    /// bare net).
    #[test]
    fn plane_net_edge_bound_caches_and_converges_without_box_wrapping_explosion() {
        let mut k = Kernel::default();
        let (b, round, _, bottom) = rounded_cube(&mut k);
        let net_surf = bare_net(&k, &b, round);
        let moved_bottom = Surface::from(crate::surface::plane::Plane::from_normal(
            Point3::new(0.0, 0.0, -2.0),
            Vec3::Z,
        ));
        let moved = [(bottom, &moved_bottom)];
        let kept = [(round, &net_surf)];
        let mut held = EdgeBounds::default();
        let r_round = local_extension_reach(
            &k,
            &b,
            faceuse_of(&b, round),
            &moved,
            &kept,
            1e-3,
            &mut held,
        )
        .unwrap()
        .unwrap();
        let cached_after_round = held.held();
        assert!(
            cached_after_round > 0,
            "plane-net edge bound must be cached"
        );
        assert!(bounds(&b, r_round.reach, 2.0), "{}", r_round.reach);
        let r_bottom = local_extension_reach(
            &k,
            &b,
            faceuse_of(&b, bottom),
            &moved,
            &kept,
            1e-3,
            &mut held,
        )
        .unwrap()
        .unwrap();
        assert!(bounds(&b, r_bottom.reach, 2.0), "{}", r_bottom.reach);

        // Verify direct piece count on a closed curved bare net (a seamed cylinder's side
        // meeting its vertically moved bottom cap) stays tiny (well below MAX_INTERVALS =
        // 16,384) via linear-predictor Krawczyk and the second call with the same `EdgeBounds`
        // evaluates zero pieces.
        let (cb, side, caps, _, _) = seamed_cylinder(&mut k, 2.0);
        let cbottom = caps
            .into_iter()
            .find(|&f| {
                let Some(SurfaceKind::Plane(p)) =
                    cb.face(f).unwrap().surface.as_ref().map(Surface::kind)
                else {
                    return false;
                };
                p.position().origin().z.abs() < 1e-6
            })
            .unwrap();
        let closed_net_surf = bare_net(&k, &cb, side);
        let Some(Exact::Net(net)) = exact_class(&k, &closed_net_surf, cb.tolerance()).unwrap()
        else {
            panic!("a closed bare net");
        };
        assert!(net.is_closed(), "seamed cylinder bare net must be closed");
        let arc = edge_between(&cb, cbottom, side);
        let plane = Tangent {
            point: Vec3::new(0.0, 0.0, -2.0),
            normal: Vec3::Z,
            raw: Vec3::Z,
        };
        let mut surfaces = exact_bits(&Exact::Plane(plane)).unwrap();
        surfaces.extend(exact_bits(&Exact::Net(net.clone())).unwrap());
        let calls = std::cell::Cell::new(0_usize);
        let guess = std::cell::Cell::new(None);
        let piece = |over: (Dv, Dv), mid: (Dv, Dv), dt: Ivl| {
            calls.set(calls.get() + 1);
            Ok(plane_net_piece(over, mid, dt, plane, &net, &guess))
        };
        let pair = EdgeQuantity::Meeting(Some(cbottom.min(side)), Some(cbottom.max(side)));
        let mut cache = EdgeBounds::default();
        let (reach, apart, _) = edge_interval_maximum(
            &Kernel::default(),
            &cb,
            arc,
            &piece,
            1e-3,
            &mut cache,
            pair,
            Some(&surfaces),
        )
        .unwrap()
        .unwrap();
        let first_calls = calls.get();
        assert!(
            reach >= 2.0 - cb.tolerance() && reach <= 2.0 + 1e-3 && !apart,
            "{reach}"
        );
        // Full 360° closed cylinder edge (4× a quarter-turn fillet): linear predictor keeps
        // piece count bounded well below 2048 (vs >60k under box-wrapping explosion).
        assert!(
            first_calls < 2048,
            "linear-predictor plane_net_piece should converge in < 2048 pieces on a full 360° edge at 1e-3 tol, took {first_calls}"
        );
        let (cached_reach, _, _) = edge_interval_maximum(
            &Kernel::default(),
            &cb,
            arc,
            &piece,
            1e-3,
            &mut cache,
            pair,
            Some(&surfaces),
        )
        .unwrap()
        .unwrap();
        assert_eq!(cached_reach.to_bits(), reach.to_bits());
        assert_eq!(
            calls.get(),
            first_calls,
            "second plane-net lookup must hit EdgeBounds with 0 piece evaluations"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
