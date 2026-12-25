
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_primitives::create_box;
    use crate::surface::plane::Plane;
    use crate::surface::surface::SurfaceKind;

    use crate::geom::attribute::{AttributeStore, ObjectKey};
    use crate::geom::object::ObjectRef;
    use crate::kernel::UpstreamFixes;
    use crate::topology::topology::Topology;

    /// DM-1.1 (tangency-labs/solidcraft#16449): a move of (0, 3, -4), length 5, turned by
    /// -0.5 rad, has gone 3.75 mm and turned 0.375 rad (the size, not signed) at 0.75 of it.
    #[test]
    fn a_motion_s_reach_is_its_length_and_turn_times_the_fraction() {
        let m = FaceMotion::new(
            Vec3::new(0.0, 3.0, -4.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            -0.5,
        )
        .unwrap();
        assert_eq!(m.reach(0.75), (3.75, 0.375));
        assert_eq!(m.reach(1.0), (5.0, 0.5));
    }

    /// The removed volume is the cylinder less the frustum, independently of how
    /// the sheets are stitched. At the hinge the circular edge closes without a cap.
    #[test]
    fn radial_sweeps_close_at_the_hinge_or_on_two_annular_caps() {
        use crate::geom::attribute::{Attribute, AttributeValue, Behavior};
        use crate::offset::draft::{draft_surface, Draft};
        let mut k = Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 10.0, 20.0)
                .unwrap();
        let f = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        b.add_attribute(
            EntityRef::Face(f),
            Attribute::long(62001, 7, Behavior::Copy),
        )
        .unwrap();
        b.add_attribute(
            EntityRef::Face(f),
            Attribute::long(62002, 9, Behavior::Temp),
        )
        .unwrap();
        // the top rim, which the cap moves in to the drafted wall
        let rim_at = |b: &Brep, e| {
            let (v, _) = crate::topology::edge::start_end_vertices(b, e).unwrap();
            crate::topology::vertex::point(b, v.unwrap()).unwrap()
        };
        let top_rim = face4::edges(&b, f, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                crate::topology::edge::faces(&b, e, None).unwrap().len() == 2
                    && (rim_at(&b, e).z - 20.0).abs() < 1e-9
            })
            .unwrap();
        b.add_attribute(
            EntityRef::Edge(top_rim),
            Attribute::long(62003, 5, Behavior::Copy),
        )
        .unwrap();
        let cylinder = b.face(f).unwrap().surface.as_ref().unwrap();
        for neutral in [0.0, -10.0] {
            let draft = Draft::new(
                Point3::new(0.0, 0.0, neutral),
                Vec3::Z,
                Vec3::Z,
                det::atan(0.1_f64),
            )
            .unwrap();
            let cone = draft_surface(&k, &b, f, &draft).unwrap().unwrap();
            if neutral == 0.0 {
                let mut contracted = b.clone_standing_for_self().unwrap();
                let target = cone.copy(&k).unwrap();
                assert_eq!(
                    contract_complete_cone(&mut k, &mut contracted, &[f], &[target]).unwrap(),
                    Some(())
                );
                let (volume, manifold) = volume_and_manifold(&k, &mut contracted);
                let expected = core::f64::consts::PI * 20.0 * (100.0 + 80.0 + 64.0) / 3.0;
                assert!(
                    manifold && (volume - expected).abs() <= 1e-9 * expected,
                    "{volume} vs {expected}"
                );
                let marked: Vec<_> = bp1::faces(&contracted, None)
                    .unwrap()
                    .into_iter()
                    .filter(|&f| {
                        contracted
                            .find_attribute(EntityRef::Face(f), 62001)
                            .is_some()
                    })
                    .collect();
                assert_eq!(marked.len(), 1);
                let moved = contracted
                    .face(marked[0])
                    .unwrap()
                    .surface
                    .as_ref()
                    .unwrap();
                let Some(crate::surface::procedural_blend::BlendRef::Draft { draft, .. }) =
                    moved.procedural_blend()
                else {
                    panic!("the resulting wall lost its draft definition");
                };
                assert_eq!(draft.recertify(&k, moved).unwrap(), 0.0);
                // the new top rim, of radius 8 at z = 20 on the drafted wall, stands for the
                // old one
                let rims: Vec<_> = bp1::edges(&contracted, None)
                    .unwrap()
                    .into_iter()
                    .filter(|&e| {
                        contracted
                            .find_attribute(EntityRef::Edge(e), 62003)
                            .is_some()
                    })
                    .collect();
                assert_eq!(rims.len(), 1);
                let p = rim_at(&contracted, rims[0]);
                assert!((p.z - 20.0).abs() < 1e-9, "{p:?}");
                assert!(((p.x * p.x + p.y * p.y).sqrt() - 8.0).abs() < 1e-9, "{p:?}");
                assert!(crate::topology::edge::faces(&contracted, rims[0], None)
                    .unwrap()
                    .contains(&marked[0]));
            }
            let (SurfaceKind::Cone(c), SurfaceKind::Cone(d)) = (cylinder.kind(), cone.kind())
            else {
                panic!("a cylinder drafted is a cone");
            };
            let slab = coaxial_slab(c, d, b.tolerance()).unwrap().unwrap();
            assert_eq!(slab.caps, [neutral != 0.0, true]);
            let (mut tool, inner, _) =
                radial_sweep(&mut k, cylinder, &cone, &slab, b.tolerance(), None).unwrap();
            crate::offset::offset_executive::p2::copy_local_sweep_attributes(
                &mut k,
                &b,
                &[(EntityRef::Face(f), EntityRef::Face(inner))],
                &mut tool,
            )
            .unwrap();
            assert!(matches!(
                tool.find_attribute(EntityRef::Face(inner), 62001)
                    .map(Attribute::value),
                Some(AttributeValue::Long(7))
            ));
            assert!(tool.find_attribute(EntityRef::Face(inner), 62002).is_none());
            assert!(tool.face(inner).is_ok());
            let (volume, manifold) = volume_and_manifold(&k, &mut tool);
            let (base, top) = (10.0 + neutral * 0.1, 8.0 + neutral * 0.1);
            let expected =
                core::f64::consts::PI * 20.0 * (300.0 - base * base - base * top - top * top) / 3.0;
            assert!(
                manifold && (volume - expected).abs() <= 1e-9 * expected,
                "{volume} vs {expected}"
            );
            let report =
                validation::check_brep(&mut k, &mut tool, validation::CheckLevel::Level2).unwrap();
            assert!(report.lines().is_empty(), "{:?}", report.lines());
        }
    }

    /// A cylinder of radius 1 standing on z = 0.3 to the height 0.7, drafted 1 in 10 about
    /// its bottom: its top rim's centre 0.3 + 0.7 is not a double and rounds. The removal is
    /// still the cylinder less the frustum of radii 1 and 0.93, closed by an annular cap on
    /// the plane through the rims' one rounded centre, not refused as off its end plane.
    #[test]
    fn a_cylinder_whose_top_rounds_contracts_with_a_cap_on_its_rims_plane() {
        use crate::offset::draft::{draft_surface, Draft};
        let mut k = Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        };
        let origin = Point3::new(0.1, 0.2, 0.3);
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, origin, 1.0, 0.7).unwrap();
        let f = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        let draft = Draft::new(origin, Vec3::Z, Vec3::Z, det::atan(0.1_f64)).unwrap();
        let cone = draft_surface(&k, &b, f, &draft).unwrap().unwrap();
        assert_eq!(
            contract_complete_cone(&mut k, &mut b, &[f], &[cone]).unwrap(),
            Some(())
        );
        let (volume, manifold) = volume_and_manifold(&k, &mut b);
        let expected = core::f64::consts::PI * 0.7 * (1.0 + 0.93 + 0.93 * 0.93) / 3.0;
        assert!(
            manifold && (volume - expected).abs() <= 1e-9 * expected,
            "{volume} vs {expected}"
        );
    }

    /// What [`notched_frustum`] puts through the frustum's top rim about (0, 10).
    #[derive(Clone, Copy)]
    enum AtTheRim {
        /// A hole of radius 1.2 from z = 40 up (#18252's notch).
        Notch,
        /// A cylinder of radius 1.2 from z = 40 to 50 added.
        Boss,
        /// A ball of radius 1.2 about (0, 10, 50) taken out.
        Pocket,
    }

    /// (#18252) A frustum of radii 25 and 10 over z 0 to 50 with a feature through its top
    /// rim, and its side.
    fn notched_frustum(k: &mut Kernel, feature: AtTheRim) -> (Brep, FaceId) {
        use crate::boolean::api_brep::{boolean_difference, boolean_union};
        use crate::primitive::api_primitives as ap;
        let frustum = ap::create_cone(k, Point3::ZERO, 25.0, 10.0, 50.0).unwrap();
        let notch = |k: &mut Kernel| {
            ap::create_cylinder(k, Point3::new(0.0, 10.0, 40.0), 1.2, 10.0).unwrap()
        };
        let b = match feature {
            AtTheRim::Notch => {
                let notch = notch(k);
                boolean_difference(k, frustum, notch).unwrap()
            }
            AtTheRim::Boss => {
                let boss = notch(k);
                boolean_union(k, frustum, boss).unwrap()
            }
            AtTheRim::Pocket => {
                let ball = ap::create_sphere(k, Point3::new(0.0, 10.0, 50.0), 1.2).unwrap();
                boolean_difference(k, frustum, ball).unwrap()
            }
        };
        let side = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(c) if c.semi_angle_deg() != 0.0
                )
            })
            .unwrap();
        (b, side)
    }

    /// The side drafted 3 degrees about z = 0, leaning in along +z (the face looks away from
    /// the axis): its radius `25 - 0.3 z` goes to `25 - k z`, `k = tan(atan 0.3 + 3 deg)`.
    fn drafted_side(k: &Kernel, b: &Brep, side: FaceId) -> Surface {
        use crate::offset::draft::{draft_surface, Draft};
        let draft = Draft::new(
            Point3::ZERO,
            Vec3::Z,
            Vec3::Z,
            3.0_f64 * core::f64::consts::PI / 180.0,
        )
        .unwrap();
        draft_surface(k, b, side, &draft).unwrap().unwrap()
    }

    /// (#18252) A frustum's side drafted in past the notch through its top rim contracts by
    /// the radial sweep: the notch's wall and floor are proved inside the old cone (the floor
    /// by its box, the wall, a cylinder parallel to the axis, by its edges), so the result is
    /// the body inside the drafted cone.
    ///
    /// The volume, worked by hand: with `k = tan(atan 0.3 + 3 deg) = 0.35803695580961387`, the
    /// drafted frustum has radii 25 and `r1 = 25 - 50 k = 7.0981522095193065` over a height
    /// of 50, `pi 50 / 3 (25^2 + 25 r1 + r1^2) = 44654.470745062039`. The notch takes from it,
    /// at each height `z`, the lens where its disc (radius `r = 1.2`, centre `d = 10` off the
    /// axis) overlaps the drafted section (radius `R = 25 - k z`),
    ///
    /// ```text
    /// A(z) = r^2 acos((d^2 + r^2 - R^2) / (2 d r)) + R^2 acos((d^2 + R^2 - r^2) / (2 d R))
    ///        - sqrt((-d + r + R)(d + r - R)(d - r + R)(d + r + R)) / 2
    /// ```
    ///
    /// from z = 40 up to where `R = d - r` (the drafted side clears the notch at
    /// `z = 16.2 / k = 45.246725895564672`).
    /// Its integral (30-digit adaptive quadrature) is 8.7978399349968248, which leaves
    /// 44645.672905127042.
    #[test]
    fn a_frustum_drafted_in_past_a_notch_through_its_rim_contracts_by_the_sweep() {
        let mut k = Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        };
        let (mut b, side) = notched_frustum(&mut k, AtTheRim::Notch);
        // the notch cuts across the side's top rim
        let old = face_ops::surface(&b, side).unwrap().unwrap();
        let found = complete_cylinder_boundary(&k, &b, side, old.natural_uv_domain_if_built())
            .unwrap()
            .expect("a side cut across by the notch");
        assert!(!found.cuts.is_empty());
        let cone = drafted_side(&k, &b, side);
        assert_eq!(
            contract_complete_cone(&mut k, &mut b, &[side], &[cone]).unwrap(),
            Some(())
        );
        let (volume, manifold) = volume_and_manifold(&k, &mut b);
        let expected = 44_645.672_905_127_042;
        assert!(
            manifold && (volume - expected).abs() <= 1e-6 * expected,
            "{volume} vs {expected}"
        );
        let report =
            validation::check_brep(&mut k, &mut b, validation::CheckLevel::Level2).unwrap();
        assert!(report.lines().is_empty(), "{:?}", report.lines());
    }

    /// (#18252) What the gate does not prove is left to the local operation, the body
    /// untouched: a boss through the same rim stands outside the old cone (its edge on the top
    /// plane runs out to radius 11.2 where the old cone's is 10, through the point of its
    /// circle farthest from the axis), so the sweep would cut it off; and a spherical pocket at
    /// the rim is a face of a kind whose maximum of the cone's equation is not proved on its
    /// boundary, with a box that reaches past the old cone.
    #[test]
    fn a_frustum_with_a_boss_or_a_ball_pocket_through_its_rim_is_left_to_the_local_operation() {
        for feature in [AtTheRim::Boss, AtTheRim::Pocket] {
            let mut k = Kernel {
                fixes: UpstreamFixes::all(),
                ..Kernel::default()
            };
            let (mut b, side) = notched_frustum(&mut k, feature);
            let (before, _) = volume_and_manifold(&k, &mut b);
            let faces = bp1::faces(&b, None).unwrap().len();
            // the feature cuts across the side's top rim, and is what is not proved
            let old = face_ops::surface(&b, side).unwrap().unwrap();
            let SurfaceKind::Cone(c) = old.kind() else {
                panic!("the side is a cone")
            };
            let found = complete_cylinder_boundary(&k, &b, side, old.natural_uv_domain_if_built())
                .unwrap()
                .expect("a side cut across by the feature");
            assert!(!found.cuts.is_empty());
            assert!(!recesses_inside(&k, &b, side, c, &found, b.tolerance()).unwrap());
            let cone = drafted_side(&k, &b, side);
            assert_eq!(
                contract_complete_cone(&mut k, &mut b, &[side], &[cone]).unwrap(),
                None
            );
            let (after, _) = volume_and_manifold(&k, &mut b);
            assert_eq!(after.to_bits(), before.to_bits());
            assert_eq!(bp1::faces(&b, None).unwrap().len(), faces);
        }
    }

    /// A recess face is proved inside the old support only from a box that holds it by
    /// construction (`enclosure`), never from the kernel's tight face box, which comes from
    /// solves for the surface's extremes. The frustum r 25 to 10 over 50 notched by the box
    /// x in [-1, 1], y in [9, 11.5], z from 40: the notch's floor at z = 40 is the rectangle of
    /// those sides, all inside the old cone there (its corners at r = sqrt(1 + 11.5^2) =
    /// 11.54 < 13). On its plane it is proved. The same rectangle as a spline (the bilinear
    /// Coons patch of its edges) has a tight box inside the old cone too, but a spline's face
    /// has no enclosure here, so it is not proved.
    #[test]
    fn a_recess_face_on_a_spline_is_not_proved_from_its_tight_box() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::primitive::api_primitives as ap;
        use solidcore_kernel::topology::brep::sheet::face_spline_sheet;
        let mut k = Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        };
        let frustum = ap::create_cone(&mut k, Point3::ZERO, 25.0, 10.0, 50.0).unwrap();
        let notch = create_box(&mut k, Point3::new(-1.0, 9.0, 40.0), 2.0, 2.5, 20.0).unwrap();
        let b = boolean_difference(&mut k, frustum, notch).unwrap();
        let surface = |f: FaceId| face_ops::surface(&b, f).unwrap().unwrap();
        let faces = bp1::faces(&b, None).unwrap();
        let side = faces
            .iter()
            .copied()
            .find(
                |&f| matches!(surface(f).kind(), SurfaceKind::Cone(c) if c.semi_angle_deg() != 0.0),
            )
            .unwrap();
        let floor = faces
            .iter()
            .copied()
            .find(|&f| {
                let at = crate::query::api_queries::face_bounding_box(&k, &b, f, true).unwrap();
                matches!(surface(f).kind(), SurfaceKind::Plane(_))
                    && (at.min().z - 40.0).abs() < 1e-9
                    && (at.max().z - 40.0).abs() < 1e-9
            })
            .expect("the notch's floor");
        let SurfaceKind::Cone(old) = surface(side).kind() else {
            panic!("the side is a cone")
        };
        let wall = OldWall::of(old, b.tolerance());
        let wall_edges = face4::edges(&b, side, None, false, None).unwrap();
        let wall_vertices = crate::query::face::p2::face_vertices(&b, side, false, None).unwrap();
        assert!(wall
            .holds_face(&k, &b, floor, &wall_edges, &wall_vertices)
            .unwrap());
        let sheet = face_spline_sheet(&mut k, &b, floor)
            .unwrap()
            .expect("the floor on its plane");
        let [spline] = bp1::faces(&sheet, None).unwrap()[..] else {
            panic!("a one-face sheet")
        };
        let spline_surface = face_ops::surface(&sheet, spline).unwrap().unwrap();
        assert!(AnalyticSupport::of(spline_surface).is_none());
        let tight = crate::query::api_queries::face_bounding_box(&k, &sheet, spline, true).unwrap();
        assert!(wall.holds(&tight), "its tight box lies inside: {tight:?}");
        assert!(!wall.holds_face(&k, &sheet, spline, &[], &[]).unwrap());
    }

    #[test]
    fn parallel_plane_origin_uses_determinants_before_rounding_the_origin_difference() {
        let k = Kernel::default();
        let t = det::powi(2.0_f64, -25) + det::powi(2.0_f64, -77);
        let x = Vec3::new(1.0, t, 0.0);
        let y = Vec3::Z;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let scale = crate::math::Vec2::new(1.0, 1.0);
        let origin = x * det::powi(2.0_f64, -53);
        let own = Surface::from(Plane::new(origin, x, y, scale, &domain));
        let coincident = Surface::from(Plane::new(x, x, y, scale, &domain));
        // Both origins lie exactly in the stored axis span, but rounding x-origin
        // first loses a low bit. Projecting that difference invents a normal move.
        assert!(exact::is_zero(&exact::det3(x, y, origin).unwrap()));
        assert!(exact::is_zero(&exact::det3(x, y, x).unwrap()));
        assert!(!exact::is_zero(
            &exact::dot(x.cross(y), x - origin).unwrap()
        ));
        let moved = moved_surface_on_own_frame(&k, &own, &coincident)
            .unwrap()
            .expect("exactly coincident planes");
        let SurfaceKind::Plane(plane) = moved.kind() else {
            panic!("a moved plane stays a plane");
        };
        assert_eq!(plane.position().origin(), origin);
        assert_eq!(plane.position().x_axis(), x);
        assert_eq!(plane.position().y_axis(), y);

        // A nonzero move must put the new origin on y=t*x-2, not merely copy it.
        let given = Surface::from(Plane::new(Vec3::new(0.0, -2.0, 0.0), x, y, scale, &domain));
        let moved = moved_surface_on_own_frame(&k, &own, &given)
            .unwrap()
            .expect("exactly parallel planes");
        let SurfaceKind::Plane(plane) = moved.kind() else {
            panic!("a moved plane stays a plane");
        };
        let p = plane.position().origin();
        assert!(p.y < -1.9, "{p:?}");
        assert!((t * p.x - p.y - 2.0).abs() <= 8.0 * f64::EPSILON, "{p:?}");
    }

    #[test]
    fn parallel_net_moves_every_control_point_using_the_given_stored_plane_axes() {
        let k = Kernel::default();
        let t = det::powi(2.0_f64, -25) + det::powi(2.0_f64, -77);
        let x = Vec3::new(1.0, t, 0.0);
        let y = Vec3::Z;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Vec3::new(0.0, -2.0, 0.0),
            x,
            y,
            crate::math::Vec2::new(1.0, 1.0),
            &domain,
        );
        assert_eq!(plane.position().x_axis(), x);
        assert_eq!(plane.position().y_axis(), y);
        // The rounded/unitized normal is not exactly perpendicular to its own
        // plane's stored x axis. Dot(normal,H) would reject this parallel net.
        assert!(!exact::is_zero(
            &exact::dot(plane.position().z_axis(), x).unwrap()
        ));
        let own = Surface::from(
            BSplineSurface::create_bilinear_surface(Vec3::ZERO, x, y, x + y).unwrap(),
        );
        let moved = moved_surface_on_own_frame(&k, &own, &Surface::from(plane))
            .unwrap()
            .expect("the whole net lies in the given stored axis span");
        let (SurfaceKind::BSpline(before), SurfaceKind::BSpline(after)) =
            (own.kind(), moved.kind())
        else {
            panic!("a moved net stays a net");
        };
        let (before, after) = (before.gw_nurb().unwrap(), after.gw_nurb().unwrap());
        assert_eq!(before.u_knots(), after.u_knots());
        assert_eq!(before.v_knots(), after.v_knots());
        let first = after.rows().flatten().next().unwrap();
        let translation = Vec3::new(first.x, first.y, first.z);
        assert!(translation.y < -1.9, "{translation:?}");
        for (a, b) in before.rows().flatten().zip(after.rows().flatten()) {
            assert_eq!(a.w, b.w);
            assert_eq!(
                Vec3::new(b.x, b.y, b.z),
                Vec3::new(a.x, a.y, a.z) + translation
            );
            assert!((t * b.x - b.y - 2.0).abs() <= 8.0 * f64::EPSILON, "{b:?}");
        }
        for [u, v] in [[0.0, 0.0], [0.25, 0.75], [0.5, 0.5], [1.0, 1.0]] {
            let uv = crate::math::Point2::new(u, v);
            let a = own.evaluate_point(&k, uv).unwrap();
            let b = moved.evaluate_point(&k, uv).unwrap();
            assert!((b - (a + translation)).length() <= 8.0 * f64::EPSILON);
            assert!((t * b.x - b.y - 2.0).abs() <= 8.0 * f64::EPSILON, "{b:?}");
        }
    }

    #[test]
    fn perpendicularity_to_the_rounded_normal_does_not_prove_parallel_planes() {
        let k = Kernel::default();
        let t = det::powi(2.0_f64, -25) + det::powi(2.0_f64, -77);
        let x = Vec3::new(1.0, t, 0.0);
        let y = Vec3::Z;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let scale = crate::math::Vec2::new(1.0, 1.0);
        let plane = Plane::new(Vec3::ZERO, x, y, scale, &domain);
        let m = plane.position().z_axis();
        let a = Vec3::new(-m.y, m.x, 0.0);
        assert!(exact::is_zero(&exact::dot(m, a).unwrap()));
        assert!(!exact::is_zero(&exact::det3(x, y, a).unwrap()));
        let given = Surface::from(plane);
        let own_plane = Surface::from(Plane::new(Vec3::ZERO, a, y, scale, &domain));
        assert!(moved_surface_on_own_frame(&k, &own_plane, &given)
            .unwrap()
            .is_none());
        // Scaling amplifies the mismatch in the control coordinates. It remains
        // exactly perpendicular to m, but not in the given plane's stored span.
        let a = a * det::powi(2.0_f64, 80);
        assert!(exact::is_zero(&exact::dot(m, a).unwrap()));
        assert!(!exact::is_zero(&exact::det3(x, y, a).unwrap()));
        let own_net = Surface::from(
            BSplineSurface::create_bilinear_surface(Vec3::ZERO, a, y, a + y).unwrap(),
        );
        assert!(moved_surface_on_own_frame(&k, &own_net, &given)
            .unwrap()
            .is_none());
    }

    /// Runs `f` with throwaway notification stores keyed by entity id, as callers with no
    /// identities of their own do.
    fn with_notifications<R>(
        b: &mut Brep,
        f: impl FnOnce(&mut Brep, &mut OffsetNotifications<'_>) -> R,
    ) -> R {
        fn key(entity: EntityRef, namespace: u64) -> ObjectRef {
            let (index, type_code) = match entity {
                EntityRef::Brep(id) => (id.index(), crate::geom::a_object::BREP_TYPE),
                EntityRef::Region(id) => (id.index(), crate::topology::Region::type_code()),
                EntityRef::Shell(id) => (id.index(), crate::topology::Shell::type_code()),
                EntityRef::Face(id) => (id.index(), crate::topology::face::p2::TYPE),
                EntityRef::Faceuse(id) => (id.index(), 16022),
                EntityRef::Loopuse(id) => (id.index(), crate::topology::loopuse::TYPE),
                EntityRef::Edge(id) => (id.index(), crate::topology::edge::TYPE),
                EntityRef::Edgeuse(id) => (id.index(), crate::topology::edgeuse::p1::TYPE),
                EntityRef::Vertex(id) => (id.index(), crate::topology::vertex::TYPE),
                EntityRef::Vertexuse(id) => (id.index(), crate::topology::vertexuse::TYPE),
                EntityRef::Loop(id) => (id.index(), crate::topology::topology::TYPE),
            };
            ObjectRef {
                key: ObjectKey((namespace << 60) | ((type_code as u64) << 32) | u64::from(index)),
                type_code,
            }
        }
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut add = |entity| {
            records.insert(key(entity, 1).key, Topology::new());
        };
        add(EntityRef::Brep(crate::topology::BrepId::from_index(0)));
        b.regions()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Region(id)));
        b.shells()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Shell(id)));
        b.faces()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Face(id)));
        b.faceuses()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Faceuse(id)));
        b.loopuses()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Loopuse(id)));
        b.edges()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Edge(id)));
        b.edgeuses()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Edgeuse(id)));
        b.vertices()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Vertex(id)));
        b.vertexuses()
            .iter()
            .for_each(|(id, _)| add(EntityRef::Vertexuse(id)));
        let result_brep = key(EntityRef::Brep(crate::topology::BrepId::from_index(0)), 3);
        records.insert(result_brep.key, Topology::new());
        let original = |e| key(e, 1);
        let result = |e| key(e, 3);
        let original_curve = |e: EdgeId, t: i64| ObjectRef {
            key: ObjectKey((5_u64 << 60) | ((t as u64) << 32) | u64::from(e.index())),
            type_code: t,
        };
        let result_curve = |e: EdgeId, t: i64| ObjectRef {
            key: ObjectKey((4_u64 << 60) | ((t as u64) << 32) | u64::from(e.index())),
            type_code: t,
        };
        let lists = |_: bool, region: crate::topology::RegionId| {
            [0_u64, 1].map(|list| ObjectRef {
                key: ObjectKey((6_u64 << 60) | (list << 32) | u64::from(region.index())),
                type_code: 0,
            })
        };
        let mut notifications = OffsetNotifications {
            records: &mut records,
            attributes: &mut attributes,
            original_key_of: &original,
            result_key_of: &result,
            original_curve_ref: &original_curve,
            result_curve_ref: &result_curve,
            boolean_source_lists: &lists,
            result_brep,
            merge_identities: None,
        };
        f(b, &mut notifications)
    }

    /// A body named by its arena identities (as an imported one is): the edges copied in
    /// from the offset own their curves under those identities, not the copy's
    /// notification ones, so the body passes its check under its own naming, and the
    /// operation returns it (the 20 mm box, its top raised to z = 25: 10000 mm³).
    #[test]
    fn an_arena_named_body_keeps_its_naming_on_the_edges_copied_in() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 20.0).unwrap();
        b.use_arena_naming().unwrap();
        let top = box_top(&k, &b);
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 25.0), Vec3::Z));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[top], vec![raised]);
        assert_eq!(why, None);
        let lines = validation::check_brep(
            &mut k,
            &mut b.clone_standing_for_self().unwrap(),
            validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(lines.is_empty(), "{lines:?}");
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold && (v - 10000.0).abs() <= 1e-9 * 10000.0, "{v}");
    }

    #[test]
    fn moves_the_top_of_a_box_and_keeps_it_a_solid() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 2.0, 2.0, 2.0).unwrap();
        let top = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = face_ops::surface(&b, f).unwrap().unwrap();
                let p = s
                    .evaluate_point(
                        &k,
                        s.natural_uv_domain_with_nurb(&k)
                            .unwrap()
                            .evaluate(0.5, 0.5),
                    )
                    .unwrap();
                (p.z - 2.0).abs() < 1e-9
            })
            .unwrap();
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 3.0), Vec3::Z));
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[top], vec![raised], notes)
        })
        .unwrap();
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 6);
        // the cached topology fields agree with the links (the public integrity check)
        crate::topology::integrity::check(&b).unwrap();
        let e = calculate_bounding_box(&k, &mut b, BoundingBoxOptions::default()).unwrap();
        // the box carries the body's tolerance
        let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
        assert!(near(e.max_at(2), 3.0) && near(e.min_at(2), 0.0) && near(e.max_at(0), 2.0));
    }

    /// A cylinder's side meets itself across its seam: given its tangent plane (open), it
    /// is refused before anything changes (fc0016 of the difftest unit kept the wrong side
    /// of an open shell, volume -877.6).
    #[test]
    fn a_seamed_face_given_a_plane_is_refused_unchanged() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0)
                .unwrap();
        let side = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                !matches!(
                    face_ops::surface(&b, f).unwrap().unwrap().kind(),
                    SurfaceKind::Plane(_)
                )
            })
            .unwrap();
        assert!(meets_itself(&b, side).unwrap());
        let before = (b.faces().len(), b.edges().len(), b.vertices().len());
        let tangent = Surface::from(Plane::from_normal(Vec3::new(1.0, 0.0, 1.0), Vec3::X));
        let e = with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[side], vec![tangent], notes)
        })
        .unwrap_err();
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported, "{e}");
        assert!(matches!(
            e.failure().map(|f| &f.reason),
            Some(crate::error::Reason::Offset(OffsetFailure::SeamOpened { face })) if *face == side
        ));
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            before
        );
    }

    #[test]
    fn a_short_surface_list_is_a_null_pointer() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let face = bp1::faces(&b, None).unwrap()[0];
        let r = with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[face], Vec::new(), notes)
        });
        let e = r.unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.operation(), OP);
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::TooFewSurfaces {
                faces: 1,
                surfaces: 0,
            })
        );
    }

    /// The top face of a 20 mm cube.
    fn box_top(k: &Kernel, b: &Brep) -> FaceId {
        bp1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = face_ops::surface(b, f).unwrap().unwrap();
                let p = s
                    .evaluate_point(
                        k,
                        s.natural_uv_domain_with_nurb(k).unwrap().evaluate(0.5, 0.5),
                    )
                    .unwrap();
                (p.z - 20.0).abs() < 1e-9
            })
            .unwrap()
    }

    /// A 20 mm cube's top given the tilted plane `z = 25 - 0.1 x - 0.2 y`, in closed form:
    /// each top vertex is the exact meet of the plane with its two side planes, `(x, y, 25 -
    /// 0.1 x - 0.2 y)`, to rounding at the part's scale; the bottom vertices, on kept faces
    /// only, stay bit for bit; the volume is the base times the height over its centre,
    /// `400 * 22 = 8800`.
    #[test]
    fn a_tilted_box_top_meets_its_sides_at_the_exact_plane_meets() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 20.0).unwrap();
        let top = box_top(&k, &b);
        let normal = Vec3::new(0.1, 0.2, 1.0);
        let tilted = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 25.0), normal));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[top], vec![tilted]);
        assert_eq!(why, None);
        let mut points: Vec<Point3> = b.vertices().iter().map(|(_, v)| v.point).collect();
        points.sort_by(|p, q| (p.z, p.x, p.y).partial_cmp(&(q.z, q.x, q.y)).unwrap());
        assert_eq!(points.len(), 8);
        for (p, (x, y)) in
            points[..4]
                .iter()
                .zip([(0.0, 0.0), (0.0, 20.0), (20.0, 0.0), (20.0, 20.0)])
        {
            assert_eq!(*p, Point3::new(x, y, 0.0), "a kept vertex moved");
        }
        for p in &points[4..] {
            let z = 25.0 - 0.1 * p.x - 0.2 * p.y;
            let on_sides = [p.x, p.y]
                .iter()
                .all(|c| c.abs() <= 1e-12 || (c - 20.0).abs() <= 1e-12);
            assert!(
                on_sides && (p.z - z).abs() <= 1e-12 * 25.0,
                "{p:?} vs z {z}"
            );
        }
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold && (v - 8800.0).abs() <= 1e-9 * 8800.0, "{v}");
    }

    /// WR-534 (the fork's tangency-labs/smlib@a1ee273): a 20 mm cube's top moved up by
    /// 60, further than the cube's size, is a sound 20 x 20 x 80 box: the neighbours'
    /// extension is derived from the moved surface (`local_extension_reach`).
    #[test]
    fn moves_the_top_of_a_box_further_than_its_size() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 20.0).unwrap();
        let top = box_top(&k, &b);
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 80.0), Vec3::Z));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[top], vec![raised]);
        assert_eq!(why, None);
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 6);
        let (v, _) = volume_and_manifold(&k, &mut b);
        assert!((v - 32000.0).abs() <= 1e-9 * 32000.0, "{v}");
    }

    /// Second review, finding 11: with the exact analytic mate (WR-495), the analytic copies
    /// of the faces' surfaces are extended by each face's derived reach (not five offset
    /// distances, 2.5 times the body's bounding radius in a local operation): a cylinder's
    /// top raised 0.5 meets its side on the exact circle there, a sound solid of the
    /// raised cylinder's volume.
    #[test]
    fn a_raised_cylinder_top_mates_on_its_exact_circle_within_the_derived_reach() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0).unwrap();
        let top = box_top(&k, &b);
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 20.5), Vec3::Z));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[top], vec![raised]);
        assert_eq!(why, None);
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        let want = crate::math::PI * 25.0 * 20.5;
        assert!((v - want).abs() <= 1e-6 * want, "{v} vs {want}");
    }

    /// The same top given a plane parametrised over the unit square, 20 mm a unit: the
    /// body built leaves the corner over (20, 20) unbuilt (the vertical edge there ends at
    /// the old top, z = 20, and the moved top's two edges into that corner end 60 from
    /// their vertex), so it is refused as not sound, the cube as it came in (a defect of
    /// its own, not of the gate: the plane through the same points parametrised by length
    /// gives the sound box above).
    #[test]
    fn a_far_top_on_a_unit_square_plane_is_refused_as_not_sound() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 20.0).unwrap();
        let top = box_top(&k, &b);
        let raised = Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 80.0),
            Vec3::X,
            Vec3::Y,
            crate::math::Vec2::new(20.0, 20.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[top], vec![raised]);
        // refused as not sound by the check after the body was built; which lines it
        // reports, and where the first one is, are incidental to how the body was built,
        // so only the class is asserted (the input's own `Debug` form is checked above)
        assert!(
            matches!(
                why,
                Some(OffsetFailure::Unsound {
                    what: crate::error::offset::Unsoundness::Check { .. }
                })
            ),
            "{why:?}"
        );
    }

    /// The volume and whether the body is a manifold solid, with the cached topology
    /// fields agreeing with the links.
    fn volume_and_manifold(k: &Kernel, b: &mut Brep) -> (f64, bool) {
        crate::topology::integrity::check(b).unwrap();
        let volume = crate::mass::integrator::properties::brep_volume_default(k, b, 1e-6).unwrap();
        (
            volume,
            crate::query::api_queries::brep_is_manifold_solid(b).unwrap(),
        )
    }

    /// The face of `b` whose surface is not a plane (a primitive's side).
    fn curved_face(b: &Brep) -> FaceId {
        bp1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                !matches!(
                    face_ops::surface(b, f).unwrap().unwrap().kind(),
                    SurfaceKind::Plane(_)
                )
            })
            .unwrap()
    }

    /// `b`'s curved face given `surface`: Ok, a manifold solid with the input's volume to
    /// rounding (the closed form `volume` to the integrator's accuracy, 1e-6), faces, edges,
    /// vertices and tolerance.
    fn given_its_own(mut k: Kernel, mut b: Brep, surface: Surface, volume: f64) {
        let face = curved_face(&b);
        let before = (b.faces().len(), b.edges().len(), b.vertices().len());
        let tolerance = b.tolerance();
        let (input, _) = volume_and_manifold(&k, &mut b);
        assert!(
            (input - volume).abs() <= 1e-6 * volume,
            "{input} vs {volume}"
        );
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[face], vec![surface], notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        assert!((v - input).abs() <= 1e-12 * input, "{v} vs {input}");
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            before
        );
        assert_eq!(b.tolerance(), tolerance);
    }

    /// A cylinder's side given the same cylinder (another surface of
    /// it, over another extent) keeps its surface and edges: the body is unchanged.
    #[test]
    fn a_cylinder_given_its_own_cylinder_is_unchanged() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let s = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), 1.0, 4.0).unwrap(),
        );
        given_its_own(k, b, s, 2.0 * std::f64::consts::PI);
    }

    #[test]
    fn a_cone_given_its_own_cone_is_unchanged() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let b = ap::create_cone(&mut k, Point3::ZERO, 2.0, 1.0, 3.0).unwrap();
        let s = Surface::from(ap::create_cone_surface(&k, Point3::ZERO, 2.0, 1.0, 3.0).unwrap());
        given_its_own(
            k,
            b,
            s,
            std::f64::consts::PI * 3.0 / 3.0 * (4.0 + 2.0 + 1.0),
        );
    }

    #[test]
    fn a_sphere_given_its_own_sphere_is_unchanged() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let b = ap::create_sphere(&mut k, Point3::new(1.0, 2.0, 3.0), 1.5).unwrap();
        let other = ap::create_sphere(&mut k, Point3::new(1.0, 2.0, 3.0), 1.5).unwrap();
        let s = face_ops::surface(&other, curved_face(&other))
            .unwrap()
            .unwrap()
            .clone();
        given_its_own(
            k,
            b,
            s,
            4.0 / 3.0 * std::f64::consts::PI * det::powi(1.5_f64, 3),
        );
    }

    #[test]
    fn a_torus_given_its_own_torus_is_unchanged() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let b = ap::create_torus(&mut k, Point3::ZERO, 3.0, 1.0).unwrap();
        let s = Surface::from(ap::create_torus_surface(&k, Point3::ZERO, 3.0, 1.0).unwrap());
        given_its_own(k, b, s, 2.0 * det::powi(std::f64::consts::PI, 2) * 3.0);
    }

    /// A whole torus's one face, meeting only itself across its seams, given the coaxial
    /// torus a half wider (its offset by 0.5): it has no neighbour, so no reach to bound,
    /// and the body grows to the new torus, `2 π² R r²`, with the same face, edges and
    /// vertex. (The reach used to be asked of the torus's class first, which has no
    /// certified bound, and the move was refused.)
    #[test]
    fn a_torus_given_a_wider_coaxial_torus_moves_to_it() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_torus(&mut k, Point3::ZERO, 3.0, 1.0).unwrap();
        let face = curved_face(&b);
        let before = (b.faces().len(), b.edges().len(), b.vertices().len());
        let s = Surface::from(ap::create_torus_surface(&k, Point3::ZERO, 3.0, 1.5).unwrap());
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[face], vec![s], notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        let want = 2.0 * det::powi(std::f64::consts::PI, 2) * 3.0 * 1.5 * 1.5;
        assert!((v - want).abs() <= 1e-6 * want, "{v} vs {want}");
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            before
        );
    }

    /// A plane through the origin with normal `(0, -t, 1)` (axes `x`, `(0, 1, t)`), and the
    /// parallel plane through `(0, s, 0)`, apart by `t s` along the normal. With `s`
    /// subnormal, or `t s` below the least normal, the products `t s` round to zero and
    /// so do their `fma` errors: rounded, the origin read as on the plane. Out of the
    /// exact range, the planes are not shown the same, so the face moves; the plane is
    /// still its own.
    #[test]
    fn a_plane_a_subnormal_coordinate_apart_is_not_its_own() {
        let plane = |t: f64, s: f64| {
            Axis2Placement::from_stored(
                Point3::new(0.0, s, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, t),
            )
        };
        for (t, s) in [(1e-14, 1e-310), (1e-14, 5e-324), (1e-30, 1e-300)] {
            let own = plane(t, 0.0);
            assert!(same_plane(&own, &own));
            assert!(!same_plane(&own, &plane(t, s)), "t = {t}, s = {s}");
            assert!(!same_plane(&plane(t, s), &own), "t = {t}, s = {s}");
        }
    }

    /// A cylinder's side given the coaxial cylinder one rounding wider moves, by a reach
    /// of rounding size: the extension of the neighbours by that tiny margin is built, and
    /// the body is the wider cylinder.
    #[test]
    fn a_cylinder_given_one_a_rounding_wider_moves_by_it() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let r = f64::from_bits(1.0_f64.to_bits() + 1);
        let s = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), r, 4.0).unwrap(),
        );
        let face = curved_face(&b);
        let tolerance = b.tolerance();
        let (input, _) = volume_and_manifold(&k, &mut b);
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[face], vec![s], notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        // no edge is kept (each touches the side), and the body keeps the input's tolerance
        // all the same
        assert_eq!(b.tolerance(), tolerance);
        // the new caps' edges are re-intersected B-splines within the body's tolerance of
        // the circles (as for any moved cylinder side), so the volume is within the
        // tolerance times the area (2 pi r h + 2 pi r^2) of the input's
        let bound = b.tolerance() * 6.0 * std::f64::consts::PI;
        assert!((v - input).abs() <= bound, "{v} vs {input}");
    }

    /// A box's top raised, its bottom's four edges kept (their
    /// faces and their vertices' faces all stay). Each is the original edge in the result:
    /// the same curve over the same interval, its tolerance and its vertices' not below
    /// the input's; the body's tolerance is the input's; the result is a manifold solid.
    #[test]
    fn a_raised_top_keeps_the_bottom_edges_as_they_were() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0).unwrap();
        let input = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0).unwrap();
        let top = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = face_ops::surface(&b, f).unwrap().unwrap();
                let p = s
                    .evaluate_point(
                        &k,
                        s.natural_uv_domain_with_nurb(&k)
                            .unwrap()
                            .evaluate(0.5, 0.5),
                    )
                    .unwrap();
                (p.z - 2.0).abs() < 1e-9
            })
            .unwrap();
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 3.0), Vec3::Z));
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[top], vec![raised], notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold && (v - 12.0).abs() <= 1e-6 * 12.0, "{v}");
        assert_eq!(b.tolerance(), input.tolerance());
        // the curve's points at its interval's ends and quarters, bit for bit
        let points = |br: &Brep, e: EdgeId| {
            let c = crate::topology::edge::curve(br, e).unwrap().unwrap();
            let i = crate::topology::edge::interval(br, e).unwrap();
            [0.0, 0.25, 0.5, 0.75, 1.0].map(|t| {
                c.evaluate_point(&k, i.min() + t * (i.max() - i.min()))
                    .unwrap()
            })
        };
        let bottom: Vec<_> = input
            .edges()
            .iter()
            .map(|(e, _)| e)
            .filter(|&e| points(&input, e).iter().all(|p| p.z == 0.0))
            .collect();
        assert_eq!(bottom.len(), 4);
        for e in bottom {
            let want = points(&input, e);
            let interval = crate::topology::edge::interval(&input, e).unwrap();
            let kept: Vec<_> = b
                .edges()
                .iter()
                .map(|(f, _)| f)
                .filter(|&f| points(&b, f) == want)
                .collect();
            let &[f] = kept.as_slice() else {
                panic!("edge {e:?}: {} copies", kept.len());
            };
            let got = crate::topology::edge::interval(&b, f).unwrap();
            assert_eq!(
                (got.min().to_bits(), got.max().to_bits()),
                (interval.min().to_bits(), interval.max().to_bits())
            );
            assert!(b.edge(f).unwrap().tolerance >= input.edge(e).unwrap().tolerance);
            let (s0, s1) = crate::topology::edge::start_end_vertices(&input, e).unwrap();
            let (t0, t1) = crate::topology::edge::start_end_vertices(&b, f).unwrap();
            for (s, t) in [(s0, t0), (s1, t1)] {
                let (s, t) = (
                    input.vertex(s.unwrap()).unwrap(),
                    b.vertex(t.unwrap()).unwrap(),
                );
                assert_eq!(s.point, t.point);
                assert!(t.tolerance >= s.tolerance);
            }
        }
    }

    /// A pyramid as the difftest unit's `Solids/pyramid.smb` is made: a rectangular base
    /// and four triangular sides, each face a bicubic B-spline patch over `[0, 1]^2` (a
    /// side's far row collapsed onto the apex), at the file's B-rep tolerance.
    fn bicubic_pyramid(k: &mut Kernel) -> Brep {
        use crate::geom::extent2d::Extent2d;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as Net;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        let (x, y, h) = (
            83.555_557_250_976_56,
            87.111_114_501_953_12,
            101.333_335_876_464_84,
        );
        let base = [
            Point3::new(-x, -y, 0.0),
            Point3::new(x, -y, 0.0),
            Point3::new(x, y, 0.0),
            Point3::new(-x, y, 0.0),
        ];
        let apex = Point3::new(0.0, 0.0, h);
        let third = |a: Point3, b: Point3, i: u32| a + (b - a) * (f64::from(i) / 3.0);
        // rows along the first side, columns towards the second
        let patch = |row: &dyn Fn(u32) -> (Point3, Point3)| {
            let net: Vec<Vec<CPoint>> = (0..4)
                .map(|i| {
                    let (a, b) = row(i);
                    (0..4)
                        .map(|j| {
                            let p = third(a, b, j);
                            CPoint::new(p.x, p.y, p.z, NOW)
                        })
                        .collect()
                })
                .collect();
            let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
            let n = Net::new(net, 3, 3, knots.clone(), knots).unwrap();
            Surface::from(BSplineSurface::from_gw_nurb(&n))
        };
        let mut surfaces = vec![patch(&|i| {
            (third(base[0], base[1], i), third(base[3], base[2], i))
        })];
        for s in 0..4 {
            let (a, b) = (base[s], base[(s + 1) % 4]);
            surfaces.push(patch(&|i| (third(a, b, i), apex)));
        }
        let mut b = crate::topology::brep::p3::new_brep(
            k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = crate::topology::topology_traverser::Marks::default();
            let this_face = |f: FaceId| crate::topology::loopuse::notify_ref(EntityRef::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            for s in surfaces {
                create_face_from_surface(k, &mut b, Some(s), &domain, &mut fenv).unwrap();
            }
        }
        p2::set_tolerance(k, &mut b, 0.001_013_333_358_765, false, true).unwrap();
        p5::stitch_and_orient(k, &mut b, &p5::StitchAndOrientOptions::default()).unwrap();
        b.refresh_cached_topology();
        b
    }

    /// gen0044 of the difftest unit: a pyramid's side replaced by the plane through its old
    /// edges (its middle point and normal there, so the same plane to rounding). Nothing
    /// moves, and the neighbours' new edges must still cross the extended surfaces'
    /// boundaries: the body is a sound manifold solid with the input's volume, the same
    /// faces, edges and vertices, and its B-spline surfaces' knot vectors are valid. The
    /// side's two edges end at the apex at two parameters (its collapsed row, a pole): the
    /// plane's face has no edge there, where it had one of no length on that face alone.
    #[test]
    fn a_pyramid_side_given_the_plane_through_its_edges_stays_sound() {
        use crate::topology::brep::validation::{check_brep, CheckLevel};
        let mut k = Kernel::default();
        let mut b = bicubic_pyramid(&mut k);
        let (input, _) = volume_and_manifold(&k, &mut b);
        let before = (b.faces().len(), b.edges().len(), b.vertices().len());
        let side = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = face_ops::surface(&b, f).unwrap().unwrap();
                let uv = b.face(f).unwrap().uv_domain.evaluate(0.5, 0.5);
                s.evaluate_normal(&k, uv, Side::Left, Side::Left).unwrap().z > 0.0
            })
            .unwrap();
        let s = face_ops::surface(&b, side).unwrap().unwrap();
        let uv = b.face(side).unwrap().uv_domain.evaluate(0.5, 0.5);
        let p = s.evaluate_point(&k, uv).unwrap();
        let n = s.evaluate_normal(&k, uv, Side::Left, Side::Left).unwrap();
        let plane = Surface::from(Plane::from_normal(Vec3::new(p.x, p.y, p.z), n));
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[side], vec![plane], notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        assert!((v - input).abs() <= 1e-9 * input, "{v} vs {input}");
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            before
        );
        b.use_arena_naming().unwrap();
        let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .lines();
        assert!(lines.is_empty(), "{lines:?}");
        for (_, f) in b.faces().iter() {
            let net = match f.surface.as_ref().map(Surface::kind) {
                Some(SurfaceKind::BSpline(s)) => s,
                Some(SurfaceKind::Plane(p)) => p.base(),
                _ => continue,
            };
            let n = net.gw_nurb().unwrap();
            for (knots, degree) in [(n.u_knots(), n.p()), (n.v_knots(), n.q())] {
                let ordered = knots.iter().zip(knots.iter().skip(1)).all(|(a, b)| a <= b);
                assert!(ordered, "{knots:?}");
                assert!(
                    knots
                        .chunk_by(|a, b| a == b)
                        .all(|run| run.len() <= degree + 1),
                    "{knots:?} degree {degree}"
                );
            }
        }
    }

    /// gen0091 of the difftest unit: a pyramid's side given the plane through its edges and
    /// the side across its apex from it moved out. The four sides no longer meet in one point:
    /// the apex splits into two vertices and a new edge between the two sides the moved one
    /// parts on the default split path. The new vertex is next to the apex, a pole of the
    /// fourth side's B-spline patch, and on no extension of it (a side's extension narrows to
    /// nothing at the pole): the side, which lies on a plane, continues as that plane. The
    /// body is the convex solid of the five planes, a sound manifold of nine edges and six
    /// vertices.
    #[test]
    fn a_pyramid_side_moved_past_its_apex_splits_it_on_the_planes_beside() {
        assert_pyramid_split_on_its_five_planes([2, 1]);
    }

    /// Both selections describe the same five-plane convex solid. Check its
    /// independent plane-intersection vertices as well as its volume and validity.
    fn assert_pyramid_split_on_its_five_planes(selection: [usize; 2]) {
        use crate::topology::brep::validation::{check_brep, CheckLevel};
        let mut k = Kernel::default();
        let mut b = bicubic_pyramid(&mut k);
        let all = bp1::faces(&b, None).unwrap();
        // the planes of the faces, each as (point, outward unit normal)
        let centre = Vec3::new(0.0, 0.0, 25.0);
        let planes: Vec<(Vec3, Vec3)> = all
            .iter()
            .map(|&f| {
                let s = face_ops::surface(&b, f).unwrap().unwrap();
                let uv = b.face(f).unwrap().uv_domain.evaluate(0.5, 0.5);
                let p = s.evaluate_point(&k, uv).unwrap();
                let n = s.evaluate_normal(&k, uv, Side::Left, Side::Left).unwrap();
                (p, if n.dot(p - centre) > 0.0 { n } else { n * -1.0 })
            })
            .collect();
        // faces: the base, then the sides along y = -y0, x = x0, y = y0, x = -x0
        let (moved, distance) = (1_usize, 0.407_738_046_172_282_6);
        let mut given = planes.clone();
        given[moved].0 = given[moved].0 + given[moved].1 * distance;
        let surfaces = selection
            .map(|i| Surface::from(Plane::from_normal(given[i].0, given[i].1)))
            .to_vec();
        let selected_faces = selection.map(|i| all[i]);
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &selected_faces, surfaces, notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            (5, 9, 6)
        );
        b.use_arena_naming().unwrap();
        for level in [CheckLevel::Level0, CheckLevel::Level1, CheckLevel::Level2] {
            let check = check_brep(&mut k, &mut b, level).unwrap();
            assert!(
                check.is_valid() && check.failure_count() == 0,
                "{selection:?} {level:?}: {:?}",
                check.lines()
            );
        }
        // the convex solid of the five planes: its corners, and its volume from its faces'
        // fans about the base's centre
        let meet = |[i, j, l]: [usize; 3]| {
            let [(p, a), (q, c), (r, e)] = [given[i], given[j], given[l]];
            let det = a.dot(c.cross(e));
            (c.cross(e) * a.dot(p) + e.cross(a) * c.dot(q) + a.cross(c) * e.dot(r)) * (1.0 / det)
        };
        let corner = |i: usize, j: usize| meet([0, i, j]);
        let (b0, b1, b2, b3) = (corner(4, 1), corner(1, 2), corner(2, 3), corner(3, 4));
        let (apex, top) = (meet([2, 3, 4]), meet([1, 2, 4]));
        let expected_vertices = [b0, b1, b2, b3, apex, top];
        let actual_vertices: Vec<_> = b.vertices().iter().map(|(_, v)| v.point).collect();
        let scale = expected_vertices
            .iter()
            .map(|p| p.max_dimension())
            .fold(0.0, f64::max);
        let same_point = |p: Vec3, q: Vec3| p.distance(q) <= 1e-9 * scale;
        for &p in &actual_vertices {
            assert!(
                expected_vertices.iter().any(|&q| same_point(p, q)),
                "{selection:?}: unexpected vertex {p:?}"
            );
        }
        for &p in &expected_vertices {
            assert!(
                actual_vertices.iter().any(|&q| same_point(p, q)),
                "{selection:?}: missing plane intersection {p:?}"
            );
        }
        let faces: [&[Vec3]; 5] = [
            &[b0, b3, b2, b1],
            &[b0, b1, top],
            &[b1, b2, apex, top],
            &[b2, b3, apex],
            &[b3, b0, top, apex],
        ];
        let o = (b0 + b2) * 0.5;
        let want: f64 = faces
            .iter()
            .map(|f| {
                f.iter()
                    .skip(1)
                    .zip(f.iter().skip(2))
                    .map(|(&p, &q)| (f[0] - o).dot((p - o).cross(q - o)) / 6.0)
                    .sum::<f64>()
            })
            .sum();
        assert!((v - want).abs() <= 1e-9 * want, "{v} vs {want}");
    }

    /// `b`'s `faces` given `surfaces`: the offset refusal (`Some`), `b` then exactly as it
    /// came in (its `Debug` form, every surface's cache included, the same before and
    /// after), or `None` when the body is returned. What a returned body is, each test
    /// asserts itself.
    fn refused_unchanged_or_returned(
        k: &mut Kernel,
        b: &mut Brep,
        faces: &[FaceId],
        surfaces: Vec<Surface>,
    ) -> Option<OffsetFailure> {
        let before = format!("{b:?}");
        let r = with_notifications(b, |b, notes| local_operation(k, b, faces, surfaces, notes));
        let e = r.err()?;
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported, "{e}");
        let Some(crate::error::Reason::Offset(why)) = e.failure().map(|f| &f.reason) else {
            panic!("not an offset refusal: {e}");
        };
        assert!(
            format!("{b:?}") == before,
            "refused ({why:?}), but the input changed"
        );
        Some(*why)
    }

    /// A 10 mm cube with its vertical edge at x = y = 10 rounded r 2, and the round.
    fn box_rounded_r2(k: &mut Kernel) -> (Brep, FaceId) {
        use crate::blend::fillet_executive::api::fillet_edges;
        use crate::topology::{edge, vertex};
        let mut b = create_box(k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let e = b
            .edges()
            .ids()
            .find(|&e| {
                let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                [s, t].into_iter().flatten().all(|v| {
                    let p = vertex::point(&b, v).unwrap();
                    p.x == 10.0 && p.y == 10.0
                })
            })
            .unwrap();
        fillet_edges(k, &mut b, &[e], 2.0, 1, 1, 1.0).unwrap();
        let round = curved_face(&b);
        (b, round)
    }

    /// A refusal leaves everything as it came in: `b` in its `Debug` form, the caches its
    /// surfaces had built before the call included (none dropped, none added), and the
    /// caller's notification records and attributes. Refused while the offset's loop gaps
    /// are closed — the straight bridge that would join a gap is not established on the
    /// face's own surface within the operation's tolerance — a cube's round given a narrower
    /// coaxial cylinder, and a split block's top piece turned and raised off its twin (no
    /// step: their planes are not parallel); `b` carries an attribute of its
    /// own, lent to the offset, and the caller's store one of the caller's.
    #[test]
    fn a_refusal_leaves_the_input_its_caches_and_the_callers_stores_as_they_were() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::primitive::api_primitives as ap;
        type Make = fn(&mut Kernel) -> (Brep, FaceId, Surface, FaceId);
        let cases: [(&str, Make); 2] = [
            // the round is the face whose offset loop's gap the bridge would join
            ("round", |k| {
                let (b, round) = box_rounded_r2(k);
                let s = ap::create_cylinder_surface(k, Point3::new(8.0, 8.0, -1.0), 1.8, 12.0);
                (b, round, Surface::from(s.unwrap()), round)
            }),
            // the split block's piece x < 30 turned 0.02 rad about the split line and raised
            // 1, on its own plane so moved: the gap the bridge would join is in the loop of
            // its twin, the top piece x > 30
            ("turned piece", |k| {
                use crate::geom::axis2_placement::Axis2Placement;
                let (b, piece) = split_block_piece(k);
                let (c, sn) = (det::cos(0.02_f64), det::sin(0.02_f64));
                let pivot = Point3::new(30.0, 0.0, 20.0);
                let turned = Point3::new(
                    c * pivot.x + sn * pivot.z,
                    pivot.y,
                    -sn * pivot.x + c * pivot.z,
                );
                let place = Axis2Placement::new(
                    pivot + Vec3::new(0.0, 0.0, 1.0) - turned,
                    Vec3::new(c, 0.0, -sn),
                    Vec3::Y,
                );
                let mut s = face_ops::surface(&b, piece).unwrap().unwrap().clone();
                s.transform(k, &place, None).unwrap();
                let twin = bp1::faces(&b, None)
                    .unwrap()
                    .into_iter()
                    .find(|&f| {
                        let face = b.face(f).unwrap();
                        let surface = face.surface.as_ref().unwrap();
                        let p = surface
                            .evaluate_point(k, face.uv_domain.evaluate(0.5, 0.5))
                            .unwrap();
                        (p.z - 20.0).abs() < 1e-9 && p.x > 30.0
                    })
                    .unwrap();
                (b, piece, s, twin)
            }),
        ];
        for (name, make) in cases {
            let mut k = Kernel::default();
            let (mut b, face, s, at) = make(&mut k);
            b.add_attribute(EntityRef::Face(face), Attribute::long(7, 1, Behavior::Copy))
                .unwrap();
            // caches built on `b`'s surfaces before the call (the copy shares their slots)
            validation::soundness(&mut k, &mut b.clone_standing_for_self().unwrap()).unwrap();
            let before = format!("{b:?}");
            let (r, stores) = with_notifications(&mut b, |b, notes| {
                let h = notes
                    .attributes
                    .insert(Attribute::long(9, 2, Behavior::Copy))
                    .unwrap();
                notes
                    .attributes
                    .add_attribute(ObjectKey(1 << 62), h)
                    .unwrap();
                let stores = (format!("{:?}", notes.records), notes.attributes.clone());
                let r = local_operation(&mut k, b, &[face], vec![s], notes);
                let after = (format!("{:?}", notes.records), notes.attributes.clone());
                (r, (stores, after))
            });
            let e = r.expect_err(name);
            assert_eq!(
                e.kind(),
                crate::error::ErrorKind::Unsupported,
                "{name}: {e}"
            );
            assert!(
                matches!(
                    e.failure().map(|f| &f.reason),
                    Some(crate::error::Reason::Offset(
                        OffsetFailure::LoopGapUncertified { face: refused }
                    )) if *refused == Some(at)
                ),
                "{name}: {e}"
            );
            assert!(format!("{b:?}") == before, "{name}: the input changed");
            assert!(stores.0 .0 == stores.1 .0, "{name}: the records changed");
            assert!(stores.0 .1 == stores.1 .1, "{name}: the attributes changed");
        }
    }

    /// The gate checks the owners against the body's naming, not against the owners the
    /// geometry records itself: an edge's curve owned under an identity no edge has
    /// fails `standing`'s owner test, where `soundness` (each geometry's recorded owner
    /// taken as right) cannot see it.
    #[test]
    fn the_gate_checks_curve_owners_against_the_bodys_naming() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0).unwrap();
        let measure = |k: &mut Kernel, b: &Brep| {
            let mut copy = b.clone_standing_for_self().unwrap();
            let standing = validation::standing(k, &mut copy).unwrap();
            let mut copy = b.clone_standing_for_self().unwrap();
            (
                standing.check,
                validation::soundness(k, &mut copy).unwrap().check,
            )
        };
        let (clean, clean_own) = measure(&mut k, &b);
        assert!(
            clean.is_valid() && clean_own.is_valid(),
            "{:?}",
            clean.lines()
        );
        // an edge's identity no edge of the body has
        let mut wrong = b.owner_identity(EntityRef::Edge(b.edges().ids().next().unwrap()));
        wrong.key = ObjectKey(wrong.key.0 ^ (1 << 40));
        let e0 = b.edges().ids().next().unwrap();
        let curve = b.edge_mut(e0).unwrap().curve.as_mut().unwrap();
        let _ = curve.set_owner(Some(wrong), None);
        let (named, own) = measure(&mut k, &b);
        assert!(
            !named.failures_beyond(&clean).is_empty(),
            "{:?}",
            named.lines()
        );
        assert!(
            own.failures_beyond(&clean_own).is_empty(),
            "{:?}",
            own.lines()
        );
    }

    /// A sound result never has its input measured: a 2 x 2 x 2 box passes the gate as the
    /// body built, and the input's copy is never checked (its standing stays unmeasured, the
    /// copy kept), so a face edit that builds runs one whole-body check, not two. The input is
    /// the box itself, so the gate's verdict is the one the eager measurement gave.
    #[test]
    fn a_sound_result_leaves_its_input_unmeasured() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0).unwrap();
        let mut input = InputStanding::of(&b).unwrap();
        refuse_unsound(&mut k, &b, &mut input).unwrap();
        assert!(input.measured.is_none() && input.copy.is_some());
    }

    /// A body whose volume's sign is not proved is refused as such: the quarter shell R 10,
    /// t 1e-6 passes the check, but its faces' boundaries lie apart by about its thickness,
    /// so the strips between them hold 0 in its enclosure whatever its cells become.
    #[test]
    fn the_gate_refuses_a_body_whose_sign_it_cannot_prove() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylindrical_box(
            &mut k,
            Point3::ZERO,
            10.0,
            10.0,
            10.0 + 1e-6,
            0.0,
            90.0,
        )
        .unwrap();
        let mut input = InputStanding::of(&b).unwrap();
        let e = refuse_unsound(&mut k, &b, &mut input).unwrap_err();
        assert!(
            matches!(
                e.failure().map(|f| &f.reason),
                Some(crate::error::Reason::Offset(OffsetFailure::Unsound {
                    what: crate::error::offset::Unsoundness::VolumeUndecided
                }))
            ),
            "{e}"
        );
    }

    /// A body whose pointer check fails is not checked further (`AssertValid` is skipped):
    /// the gate refuses it even where its input failed the pointer check alike, rather
    /// than finding nothing beyond the input's failures.
    #[test]
    fn the_gate_refuses_a_body_whose_geometry_it_cannot_check() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0).unwrap();
        let e = b.edges().ids().next().unwrap();
        b.edge_mut(e).unwrap().curve = None;
        let mut input = InputStanding::of(&b).unwrap();
        let e = refuse_unsound(&mut k, &b, &mut input).unwrap_err();
        // a body that fails the check has the input measured, to hold it to what it adds
        let measured = input.measured.as_ref().expect("the input measured");
        assert!(
            measured.check.assert_valid.is_none(),
            "{:?}",
            measured.check.lines()
        );
        assert!(
            matches!(
                e.failure().map(|f| &f.reason),
                Some(crate::error::Reason::Offset(OffsetFailure::Unsound {
                    what: crate::error::offset::Unsoundness::GeometryUnchecked
                }))
            ),
            "{e}"
        );
    }

    /// A torus face meets itself across seams both ways round; a cylinder
    /// is closed one way only, so one seam would have no edge: refused before anything
    /// changes.
    #[test]
    fn a_torus_given_a_cylinder_is_refused_as_a_seam_opened() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_torus(&mut k, Point3::ZERO, 3.0, 1.0).unwrap();
        let face = curved_face(&b);
        let s = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -2.0), 3.5, 4.0).unwrap(),
        );
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![s]);
        assert!(
            matches!(why, Some(OffsetFailure::SeamOpened { face: f }) if f == face),
            "{why:?}"
        );
    }

    /// `b`'s curved face, a full turn of a cone or cylinder, given `given`, a coaxial one
    /// of another radius whose own parameters do not carry the face's seam (`keeps_seams`
    /// refuses it as it came): built (#13721) on the face's own surface offset onto it, a
    /// manifold solid of the closed-form `volume` (to the integrator's 1e-6) with the
    /// faces, edges and vertices it had, the face on a cone of `radius` at the height
    /// `height` (along z).
    fn a_full_turn_given_a_coaxial_cone_is_built(
        mut k: Kernel,
        mut b: Brep,
        given: Surface,
        volume: f64,
        (height, radius): (f64, f64),
    ) {
        let face = curved_face(&b);
        assert!(meets_itself(&b, face).unwrap());
        assert!(!keeps_seams(&k, &mut b, face, &given).unwrap());
        let before = (b.faces().len(), b.edges().len(), b.vertices().len());
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![given]);
        assert!(why.is_none(), "{why:?}");
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold);
        assert!((v - volume).abs() <= 1e-6 * volume, "{v} vs {volume}");
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            before
        );
        let side = curved_face(&b);
        let s = face_ops::surface(&b, side).unwrap().unwrap();
        let SurfaceKind::Cone(c) = s.kind() else {
            panic!("the side is not on a cone: {s:?}");
        };
        let p = c.rev().position();
        let at = c.radius((Point3::new(0.0, 0.0, height) - p.origin()).dot(p.z_axis()));
        assert!((at - radius).abs() <= 1e-9, "{at} vs {radius}");
    }

    /// A cylinder's side given a coaxial cylinder of another radius. A cylinder's u is its
    /// arc length, of period `2π r`: the side's UV loops, copied onto the given surface, run
    /// u over `[0, 2π]` (radius 1), which on radius 1.5 is two thirds of the way round and on
    /// 0.5 twice round, so its seam lines (u = 0 and u = 2π) lift to two different rulings
    /// there and the seam has no edge (it was refused as a seam opened; before the seams were
    /// matched, the body was built and the gate refused it: an edge's curve owner, #61, and
    /// a vertex an edge is not on, #82). The side takes its own cylinder offset onto the
    /// given one, whose parameters are its own: the cylinder of radius 1.5 or 0.5 and
    /// height 2, `2π r²`.
    #[test]
    fn a_cylinder_given_a_coaxial_cylinder_of_another_radius_is_built_on_its_own_parameters() {
        use crate::primitive::api_primitives as ap;
        for radius in [1.5, 0.5] {
            let mut k = Kernel::default();
            let b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
            let s = Surface::from(
                ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), radius, 4.0).unwrap(),
            );
            let volume = 2.0 * crate::math::PI * radius * radius;
            a_full_turn_given_a_coaxial_cone_is_built(k, b, s, volume, (1.0, radius));
        }
    }

    /// A cylinder's side given a coaxial cylinder of radius 1.5 whose seam is turned 1 rad
    /// about the axis: the side takes its own cylinder offset onto it, its seam where it
    /// was (the given frame is not used): `2π 1.5²`.
    #[test]
    fn a_cylinder_given_a_wider_cylinder_with_its_seam_turned_is_built_on_its_own_parameters() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let mut s = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), 1.5, 4.0).unwrap(),
        );
        let (c, n) = (det::cos(1.0), det::sin(1.0));
        let turn = Axis2Placement::new(Point3::ZERO, Vec3::new(c, n, 0.0), Vec3::new(-n, c, 0.0));
        s.transform(&k, &turn, None).unwrap();
        let volume = 2.0 * crate::math::PI * 1.5 * 1.5;
        a_full_turn_given_a_coaxial_cone_is_built(k, b, s, volume, (1.0, 1.5));
    }

    /// A 10 x 10 x 2 plate with a hole of radius 2 through it at (5, 5), its wall (a full
    /// turn, facing the axis) given the coaxial cylinder of radius 3 or 1.5: the wall takes
    /// its own cylinder offset onto it, the plate less the new hole, `200 − 2π r²`.
    #[test]
    fn a_hole_wall_given_a_coaxial_cylinder_of_another_radius_is_built_on_its_own_parameters() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::primitive::api_primitives as ap;
        for radius in [3.0, 1.5] {
            let mut k = Kernel::default();
            let plate = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 2.0).unwrap();
            let hole = ap::create_cylinder(&mut k, Point3::new(5.0, 5.0, -1.0), 2.0, 4.0).unwrap();
            let mut b = boolean_difference(&mut k, plate, hole).unwrap();
            b.refresh_cached_topology();
            let s = Surface::from(
                ap::create_cylinder_surface(&k, Point3::new(5.0, 5.0, -1.0), radius, 4.0).unwrap(),
            );
            let volume = 200.0 - 2.0 * crate::math::PI * radius * radius;
            a_full_turn_given_a_coaxial_cone_is_built(k, b, s, volume, (1.0, radius));
        }
    }

    /// A cylinder's side given a coaxial cone (another semi-angle: no offset of its
    /// cylinder) keeps the refusal: its copied seam lines are not the cone's own, and no
    /// surface with its parameters is the cone.
    #[test]
    fn a_cylinder_given_a_coaxial_cone_is_refused_as_a_seam_opened() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let s = Surface::from(
            ap::create_cone_surface(&k, Point3::new(0.0, 0.0, -1.0), 2.0, 1.0, 4.0).unwrap(),
        );
        let own = face_ops::surface(&b, face).unwrap().unwrap().clone();
        let domain = b.face(face).unwrap().uv_domain;
        assert!(
            coaxial_cone_on_own_parameters(&k, &own, &s, &domain, b.tolerance())
                .unwrap()
                .is_none()
        );
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![s]);
        assert!(
            matches!(why, Some(OffsetFailure::SeamOpened { face: f }) if f == face),
            "{why:?}"
        );
    }

    /// #27457: a seam's lines may lie off the new surface's seam by what the seam edge's
    /// tolerance t leaves. A cylinder's side of radius 1 given a coaxial one of radius 1 + d
    /// keeps its line at u = 2 pi, 2 pi d short of the new seam's parameter 2 pi (1 + d). The
    /// circle is four degree-2 rational quarters, the middle weight cos 45, whose speed at a
    /// quarter's end is 2 cos 45 |P1 - P0| / (pi / 2) = 2 sqrt 2 / pi, so the line lifts
    /// 4 sqrt 2 d off the seam to first order in d: kept just below t, refused just above it.
    #[test]
    fn a_seam_line_off_the_new_seam_is_kept_to_the_seam_edges_tolerance() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let t = crate::topology::face::p4::edges(&b, face, None, false, None)
            .unwrap()
            .into_iter()
            .map(|e| crate::topology::edge::tolerance(&b, e).unwrap())
            .fold(0.0, f64::max);
        assert!(t > 0.0 && t < 1e-3, "{t}");
        for (share, kept) in [(0.5, true), (0.99, true), (1.01, false), (100.0, false)] {
            let radius = 1.0 + share * t / (4.0 * std::f64::consts::SQRT_2);
            let s = Surface::from(
                ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), radius, 4.0).unwrap(),
            );
            assert!(!keeps_seams(&k, &mut b, face, &s).unwrap(), "{share}");
            assert_eq!(
                seams_kept(&k, &mut b, face, &s, true).unwrap(),
                kept,
                "{share}"
            );
        }
    }

    /// Second review, finding 6: a cylinder's side given a cylinder of its radius off its own
    /// axis (1e-12: any offset will do, as `is_own_surface` compares exactly; so not its
    /// own surface) with u and v swapped is closed in one direction, as the side is, but
    /// round its v: the side's seam lines (u = 0 and u = 2π) lift to two circles 2π apart
    /// along the axis, so the seam has no edge there (it was refused as a seam opened).
    /// Unswapped, it keeps the seam. Swapped, it is the side's own cylinder to rounding, so
    /// (#13721) the side takes its own cylinder offset onto it by nothing, whose parameters
    /// are its own: the body is built as it was, `2π`. Its own cylinder swapped is its own
    /// surface (`SwapUV` keeps the definition, WR-701, and the parametrisation is not
    /// compared): the face keeps its own copy.
    #[test]
    fn a_cylinder_given_its_cylinder_swapped_keeps_its_own_parameters() {
        use crate::primitive::api_primitives as ap;
        {
            let mut k = Kernel::default();
            let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
            let face = curved_face(&b);
            let mut s = Surface::from(
                ap::create_cylinder_surface(&k, Point3::new(1e-12, 0.0, -1.0), 1.0, 4.0).unwrap(),
            );
            assert!(keeps_seams(&k, &mut b, face, &s).unwrap());
            s.swap_uv(&k).unwrap();
            a_full_turn_given_a_coaxial_cone_is_built(k, b, s, 2.0 * crate::math::PI, (1.0, 1.0));
        }
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let mut own = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), 1.0, 4.0).unwrap(),
        );
        own.swap_uv(&k).unwrap();
        assert!(is_own_surface(
            face_ops::surface(&b, face).unwrap().unwrap(),
            &own
        ));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![own]);
        assert!(why.is_none(), "{why:?}");
    }

    /// The largest tolerance of `face`'s edges.
    fn largest_edge_tolerance(b: &Brep, face: FaceId) -> f64 {
        crate::topology::face::p4::edges(b, face, None, false, None)
            .unwrap()
            .into_iter()
            .map(|e| crate::topology::edge::tolerance(b, e).unwrap())
            .fold(0.0, f64::max)
    }

    /// A closed square tube net, degree 1 both ways, over `domain` with 4 spans round
    /// (u) and 64 along (v): its first and last columns are one, except the last column's
    /// point at the v knot 4/64, moved by `moved` along x, and the last column's weights,
    /// `last_weight` (a rational net when not 1, its points the same).
    fn tube(domain: &Extent2d, moved: f64, last_weight: f64) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        let (u0, u1, v0, v1) = (domain.min.x, domain.max.x, domain.min.y, domain.max.y);
        let corners = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0)];
        let rational = last_weight != 1.0;
        let net: Vec<Vec<CPoint>> = corners
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                (0..=64_u32)
                    .map(|j| {
                        let z = 2.0 * f64::from(j) / 64.0;
                        let last = i == 4;
                        let x = if last && j == 4 { x + moved } else { x };
                        match (rational, last) {
                            (false, _) => CPoint::new(x, y, z, NOW),
                            (true, false) => CPoint::new(x, y, z, 1.0),
                            (true, true) => CPoint::new(
                                x * last_weight,
                                y * last_weight,
                                z * last_weight,
                                last_weight,
                            ),
                        }
                    })
                    .collect()
            })
            .collect();
        let du = (u1 - u0) / 4.0;
        let u = vec![u0, u0, u0 + du, u0 + 2.0 * du, u0 + 3.0 * du, u1, u1];
        let mut v = vec![v0];
        v.extend((0..64_u32).map(|j| v0 + (v1 - v0) * f64::from(j) / 64.0));
        v.push(v1);
        v.push(v1);
        let n = crate::nurbs::srf_basic::Surface::new(net, 1, 1, u, v).unwrap();
        Surface::from(BSplineSurface::from_nurb(n, false))
    }

    /// A saved seam can have independently rounded trim ends. Exercise the same
    /// face/edge-use gate as a replacement, with both trim orientations kept.
    #[test]
    fn a_reopened_linear_seam_keeps_its_physical_coverage() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::primitive::api_primitives::create_cylinder;
        use crate::topology::edgeuse::{get_or_create_uv_trim_curve, p1 as eu};
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let domain = face_ops::surface(&b, face)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        let support = tube(&domain, 0.0, 1.0);
        let mut owners = BTreeMap::new();
        for edge in face4::edges(&b, face, None, false, None).unwrap() {
            let uses: Vec<_> = crate::topology::edge::edgeuses(&b, edge, None, None)
                .unwrap()
                .into_iter()
                .filter(|&u| eu::face(&b, u).unwrap() == Some(face))
                .collect();
            if uses.len() <= 2 {
                continue;
            }
            for u in uses {
                get_or_create_uv_trim_curve(&k, &mut b, u, false, false, true).unwrap();
                let (curve, owner) = eu::uv_trim_curve(&b, u).unwrap();
                let line = uv_line(&k, curve.unwrap()).unwrap().unwrap();
                let side = seam_end(&line, true, domain.min.x, domain.max.x).unwrap();
                owners.insert(owner.unwrap(), (side, line.ends[0].y <= line.ends[1].y));
            }
        }
        assert_eq!(owners.len(), 2);
        for (missing, expected) in [(0.0, true), (2e-15, true), (0.25, false)] {
            for (&u, &(side, forward)) in &owners {
                let (x, stop) = match side {
                    SeamEnd::Low => (domain.min.x, domain.max.y),
                    SeamEnd::High => (domain.max.x, domain.max.y - missing),
                };
                let (a, b_end) = if forward {
                    (domain.min.y, stop)
                } else {
                    (stop, domain.min.y)
                };
                let points = vec![CPoint::new(x, a, 0.0, NOW), CPoint::new(x, b_end, 0.0, NOW)];
                let curve = Nurb::new(points, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
                let uv = Curve::from(BSplineCurve::from_nurb(curve, 2, true));
                eu::set_uv_trim_curve(
                    &mut b,
                    u,
                    eu::UvTrimCurveArg::New(Box::new(uv)),
                    0.0,
                    true,
                    None,
                )
                .unwrap();
            }
            assert_eq!(
                keeps_seams(&k, &mut b, face, &support).unwrap(),
                expected,
                "missing {missing}"
            );
        }
    }

    /// A closed two-unit tube has unit speed along its seam on the chosen v domain.
    /// Two separately stored linear trims need not end at the same parameter: check the
    /// part missing from the shorter trim as well as the gap between the two boundaries.
    #[test]
    fn unequal_linear_seam_trims_spend_the_edge_tolerance_on_missing_coverage() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as Nurb;
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 2.0);
        let tolerance = 0.00008;
        let trim = |u, a, b| {
            let points = vec![CPoint::new(u, a, 0.0, NOW), CPoint::new(u, b, 0.0, NOW)];
            let curve = Nurb::new(points, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
            uv_line(&k, &Curve::from(BSplineCurve::from_nurb(curve, 2, true)))
                .unwrap()
                .unwrap()
        };
        let within = |start, stop, opening| {
            let trims = [trim(0.0, 0.0, 2.0), trim(1.0, stop, start)];
            unequal_seam_extents_within(
                &k,
                &tube(&domain, opening, 1.0),
                true,
                &domain,
                &trims,
                tolerance,
            )
            .unwrap()
        };
        assert!(within(5.55e-16, 2.0 - 1.11e-15, 0.0));
        assert!(within(0.75 * tolerance, 2.0, 0.0));
        // At equality the outward bound has no rounding allowance.
        assert!(!within(tolerance, 2.0, 0.0));
        assert!(!within(1.25 * tolerance, 2.0, 0.0));
        assert!(!within(0.0, 2.0 - 1.25 * tolerance, 0.0));
        assert!(!within(0.5 * tolerance, 2.0, 0.75 * tolerance));
        assert!(!within(-1e-15, 2.0, 0.0));
    }

    /// A cylinder side given a closed tube net over its own domain keeps its seam: the
    /// lines are the net's domain ends, and its first and last columns are one, so the
    /// certified gap is 0. One last-column point moved by 10 times the edge's tolerance, at
    /// the v knot 4/64, opens the seam only between the knots 3/64 and 5/64 (where the
    /// side's seam spans the domain, between the points t = i/8 the seam was once lifted at,
    /// which saw no gap): the column bound refuses it.
    #[test]
    fn a_seam_opening_between_the_old_samples_is_refused() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let domain = face_ops::surface(&b, face)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        let tolerance = largest_edge_tolerance(&b, face);
        assert!(keeps_seams(&k, &mut b, face, &tube(&domain, 0.0, 1.0)).unwrap());
        let opened = tube(&domain, 10.0 * tolerance, 1.0);
        assert!(!keeps_seams(&k, &mut b, face, &opened).unwrap());
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![opened]);
        assert!(
            matches!(why, Some(OffsetFailure::SeamOpened { face: f }) if f == face),
            "{why:?}"
        );
    }

    /// A closed net whose last column carries other weights than its first (the same
    /// points) has no column certificate (the two boundary isos do not share one rational
    /// basis), so the seam is refused rather than decided by samples.
    #[test]
    fn a_closed_net_whose_end_columns_differ_in_weight_is_refused() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let domain = face_ops::surface(&b, face)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        assert!(!keeps_seams(&k, &mut b, face, &tube(&domain, 0.0, 2.0)).unwrap());
    }

    /// A cylinder's side given an offset of a coaxial cylinder of its own radius (its
    /// lines on the offset's domain ends): an offset surface has no seam certificate, so
    /// it is refused as a seam opened before anything changes.
    #[test]
    fn a_cylinder_given_an_offset_surface_is_refused_as_a_seam_opened() {
        use crate::primitive::api_primitives as ap;
        use crate::surface::offset_surface::OffsetSurface;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let base = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), 1.0, 4.0).unwrap(),
        );
        let s = Surface::from(OffsetSurface::new(&k, 0.25, base, true, 0).unwrap());
        assert!(!keeps_seams(&k, &mut b, face, &s).unwrap());
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![s]);
        assert!(
            matches!(why, Some(OffsetFailure::SeamOpened { face: f }) if f == face),
            "{why:?}"
        );
    }

    /// An `OffsetSurface` of a smooth closed B-spline net keeps its seam when both its base
    /// position gap and normal gap across the seam are certified within tolerance, while an
    /// `OffsetSurface` of a closed tube with a 90° crease at its seam opens its seam and is
    /// refused as `SeamOpened`.
    #[test]
    fn offset_surface_of_smooth_bspline_keeps_seam_while_creased_tube_is_refused() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::primitive::api_primitives as ap;
        use crate::surface::offset_surface::OffsetSurface;
        let mut k = Kernel::default();
        let mut b = ap::create_cylinder(&mut k, Point3::ZERO, 1.0, 2.0).unwrap();
        let face = curved_face(&b);
        let domain = face_ops::surface(&b, face)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        // Smooth closed B-spline over the cylinder's own natural domain (from the cylinder's NURB).
        let base_nurb = crate::blend::fillet_section::station::as_b_spline(
            &k,
            face_ops::surface(&b, face).unwrap().unwrap(),
        )
        .unwrap()
        .unwrap()
        .gw_nurb()
        .unwrap()
        .clone();
        let smooth_bspline = Surface::from(BSplineSurface::from_nurb(base_nurb, false));
        let smooth_off =
            Surface::from(OffsetSurface::new(&k, 0.25, smooth_bspline, true, 0).unwrap());
        assert!(keeps_seams(&k, &mut b, face, &smooth_off).unwrap());

        // Creased square tube over the same domain: its offset opens a gap across the 90° seam.
        let creased_off =
            Surface::from(OffsetSurface::new(&k, 0.25, tube(&domain, 0.0, 1.0), true, 0).unwrap());
        assert!(!keeps_seams(&k, &mut b, face, &creased_off).unwrap());
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[face], vec![creased_off]);
        assert!(
            matches!(why, Some(OffsetFailure::SeamOpened { face: f }) if f == face),
            "{why:?}"
        );
    }

    /// A 10 mm cube's vertical edge rounded r 2, the round given the narrower coaxial
    /// cylinder r 1.8. The sides x = 10 and y = 10 pass it 0.2 off, so their tangent edges
    /// are apart, and the construction cannot establish the gap's straight bridge on the
    /// round within tolerance. It names the original round and refuses without changing
    /// the input. (A wider cylinder is met on the corner's side:
    /// `tangent_edges_a_round_given_a_wider_coaxial_cylinder_meets_its_sides_on_the_corner_side`.)
    #[test]
    fn a_round_given_a_narrower_coaxial_cylinder_is_refused_at_its_loop_gap() {
        use crate::primitive::api_primitives as ap;
        let mut k = Kernel::default();
        let (mut b, round) = box_rounded_r2(&mut k);
        let s = Surface::from(
            ap::create_cylinder_surface(&k, Point3::new(8.0, 8.0, -1.0), 1.8, 12.0).unwrap(),
        );
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[round], vec![s]);
        assert_eq!(
            why,
            Some(OffsetFailure::LoopGapUncertified { face: Some(round) })
        );
    }

    /// The former flag-off refusal is no longer a default behaviour. With the same
    /// two replacement planes selected in reverse order, the unconditional split
    /// must still build the analytically checked five-plane solid, not just succeed.
    #[test]
    fn a_pyramid_side_split_is_independent_of_replacement_selection_order() {
        assert_pyramid_split_on_its_five_planes([1, 2]);
    }

    /// A 20 mm cube of bilinear B-spline faces whose bottom (z = 0) carries a defect of its
    /// own: its u knot 0.5 twice, over the degree, the middle control points doubled so the
    /// face is whole, and placed off the middle so that the patch is not a plane
    /// parametrised by length. Its two edges along x, its iso lines, keep the knot: they
    /// fail `SmBSplineCurve` test 2 (an internal knot of multiplicity above the degree).
    fn cube_with_a_defective_bottom(k: &mut Kernel) -> Brep {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as Net;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        let c = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, NOW);
        let bilinear = |a: Point3, b: Point3, d: Point3| {
            // corners a, a + (b - a), a + (d - a), rows along b - a
            let e = b + (d - a);
            let net = vec![
                vec![c(a.x, a.y, a.z), c(d.x, d.y, d.z)],
                vec![c(b.x, b.y, b.z), c(e.x, e.y, e.z)],
            ];
            let knots = vec![0.0, 0.0, 1.0, 1.0];
            let n = Net::new(net, 1, 1, knots.clone(), knots).unwrap();
            Surface::from(BSplineSurface::from_gw_nurb(&n))
        };
        let p = Point3::new;
        let s = 20.0;
        let bottom = {
            let row = |x: f64| vec![c(x, 0.0, 0.0), c(x, s, 0.0)];
            let net = vec![row(0.0), row(5.0), row(5.0), row(s)];
            let n = Net::new(
                net,
                1,
                1,
                vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            Surface::from(BSplineSurface::from_gw_nurb(&n))
        };
        let surfaces = vec![
            bottom,
            bilinear(p(0.0, 0.0, s), p(s, 0.0, s), p(0.0, s, s)),
            bilinear(p(0.0, 0.0, 0.0), p(s, 0.0, 0.0), p(0.0, 0.0, s)),
            bilinear(p(0.0, s, 0.0), p(s, s, 0.0), p(0.0, s, s)),
            bilinear(p(0.0, 0.0, 0.0), p(0.0, s, 0.0), p(0.0, 0.0, s)),
            bilinear(p(s, 0.0, 0.0), p(s, s, 0.0), p(s, 0.0, s)),
        ];
        let mut b = crate::topology::brep::p3::new_brep(
            k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = crate::topology::topology_traverser::Marks::default();
            let this_face = |f: FaceId| crate::topology::loopuse::notify_ref(EntityRef::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            for s in surfaces {
                create_face_from_surface(k, &mut b, Some(s), &domain, &mut fenv).unwrap();
            }
        }
        p5::stitch_and_orient(k, &mut b, &p5::StitchAndOrientOptions::default()).unwrap();
        b.refresh_cached_topology();
        b
    }

    /// The failure classes of `b`'s check ([`validation::soundness`], on a copy).
    fn failure_classes(k: &mut Kernel, b: &Brep) -> BTreeMap<FailureClass, usize> {
        let mut copy = b.clone_standing_for_self().unwrap();
        validation::soundness(k, &mut copy)
            .unwrap()
            .check
            .failure_classes()
    }

    /// The gate holds the operation to what it adds: a cube whose bottom fails its check
    /// on its own, its top raised by 5, is returned (the bottom untouched, its failure
    /// the input's), a manifold solid of the raised volume whose check has no failure
    /// class beyond the input's.
    #[test]
    fn a_failure_the_input_has_on_an_untouched_face_is_not_the_operations() {
        let mut k = Kernel::default();
        let mut b = cube_with_a_defective_bottom(&mut k);
        let had = failure_classes(&mut k, &b);
        assert_eq!(
            had.get(&FailureClass::Report {
                reporting_type: crate::geom::assert_array::labels::B_SPLINE_CURVE_TYPE,
                list_index: 0,
                test_index: 2,
                owner_type: crate::geom::assert_array::labels::B_SPLINE_CURVE_TYPE,
            }),
            Some(&2),
            "{had:?}"
        );
        let (v0, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold && (v0 - 8000.0).abs() <= 1e-9 * 8000.0, "{v0}");
        let top = box_top(&k, &b);
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 25.0), Vec3::Z));
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &[top], vec![raised], notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        assert!(manifold && (v - 10000.0).abs() <= 1e-9 * 10000.0, "{v}");
        let has = failure_classes(&mut k, &b);
        assert!(
            has.iter().all(|(c, n)| had.get(c).is_some_and(|m| n <= m)),
            "{has:?} vs {had:?}"
        );
    }

    /// The same cube, its top given a roof with a ridge: a degree-1 B-spline patch whose
    /// interior knot is a crease. The roof is a bare net beside the sides, and the reach is
    /// bounded where it meets them (across the crease too: the net is continuous there), so
    /// a body is built; it fails more of the check than the cube did (the sides along the
    /// ridge meet the roof in a kinked line), so the gate refuses it as `Unsound`, and the
    /// cube is as it came in, with the input's own failures.
    #[test]
    fn a_creased_roof_on_a_defective_input_is_refused_as_unsound() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as Net;
        let mut k = Kernel::default();
        let mut b = cube_with_a_defective_bottom(&mut k);
        let had = failure_classes(&mut k, &b);
        assert!(!had.is_empty());
        let top = box_top(&k, &b);
        let row = |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 20.0, z, NOW)];
        let net = vec![row(0.0, 25.0), row(10.0, 27.0), row(20.0, 25.0)];
        let roof = Net::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let roof = Surface::from(BSplineSurface::from_gw_nurb(&roof));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[top], vec![roof]);
        assert!(
            matches!(
                why,
                Some(OffsetFailure::Unsound {
                    what: crate::error::offset::Unsoundness::Check { .. }
                })
            ),
            "{why:?}"
        );
        assert_eq!(failure_classes(&mut k, &b), had);
    }

    /// [`BrepCheck::failures_beyond`](validation::BrepCheck::failures_beyond) counts per
    /// class: a class the input has as many lines of is not listed, one more line of it
    /// is, and a class the input lacks is.
    #[test]
    fn failures_beyond_counts_lines_per_class() {
        use crate::geom::assert_array::labels::SURFACE_TYPE;
        use crate::geom::assert_array::{AssertArray, AssertReport, ObjectKey, ReportSpec};
        // (each report about its own surface: the array keeps one of equal reports)
        let report = |test_index: u64, owner: u64| {
            AssertReport::new(ReportSpec {
                test_index,
                test_class: SURFACE_TYPE,
                owner: Some(ObjectKey(owner)),
                owner_type: SURFACE_TYPE,
                ..ReportSpec::default()
            })
            .unwrap()
        };
        let check = |tests: &[u64]| {
            let mut reports = AssertArray::new();
            for (owner, &t) in (0..).zip(tests) {
                assert!(reports.add_unique_delete_duplicate(report(t, owner)));
            }
            validation::BrepCheck {
                pointers: validation::PointerCheck::Passed,
                pointer_reports: AssertArray::new(),
                assert_valid: Some(tests.is_empty()),
                reports,
            }
        };
        let input = check(&[4, 4, 6]);
        assert!(check(&[4, 6]).failures_beyond(&input).is_empty());
        assert!(check(&[4, 4, 6]).failures_beyond(&input).is_empty());
        let more = check(&[4, 4, 4, 6]).failures_beyond(&input);
        assert_eq!(more.len(), 1);
        assert_eq!(more.first().map(|&(_, n)| n), Some(1));
        let other = check(&[5]).failures_beyond(&input);
        assert!(matches!(
            other.as_slice(),
            [(FailureClass::Report { test_index: 5, .. }, 1)]
        ));
    }

    /// A 20 mm cube with its vertical edge at x = y = 20 rounded r 5.
    fn cube_rounded_r5(k: &mut Kernel) -> Brep {
        use crate::blend::fillet_executive::api::fillet_edges;
        use crate::topology::{edge, vertex};
        let mut b = create_box(k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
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
        b
    }

    /// The face of `b` on the plane x = `x`.
    fn face_on_x(k: &Kernel, b: &Brep, x: f64) -> FaceId {
        bp1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = face_ops::surface(b, f).unwrap().unwrap();
                matches!(s.kind(), SurfaceKind::Plane(_)) && {
                    let uv = b.face(f).unwrap().uv_domain.evaluate(0.5, 0.5);
                    let p = s.evaluate_point(k, uv).unwrap();
                    let n = s.evaluate_normal(k, uv, Side::Left, Side::Left).unwrap();
                    (p.x - x).abs() < 1e-9 && n.x.abs() > 0.99
                }
            })
            .unwrap()
    }

    /// `∫ √(R² − u²) du` from 0 to `u`.
    fn quarter_disc_area(radius: f64, u: f64) -> f64 {
        0.5 * (u * (radius * radius - u * u).sqrt() + radius * radius * det::asin(u / radius))
    }

    /// The fix sets the tangent-edge cases run with: none (the kernel's default) and every
    /// one (as an application turns them on).
    fn tangent_edge_fixes() -> [UpstreamFixes; 2] {
        [UpstreamFixes::default(), UpstreamFixes::all()]
    }

    /// The cube's round r 5 given the coaxial cylinder r 5.1 (moved out 0.1), the operation
    /// run with `fixes`.
    fn round_moved_out(k: &mut Kernel, fixes: UpstreamFixes) -> (Brep, Option<OffsetFailure>) {
        use crate::primitive::api_primitives as ap;
        let mut b = cube_rounded_r5(k);
        k.fixes = fixes;
        let round = curved_face(&b);
        let wider = Surface::from(
            ap::create_cylinder_surface(k, Point3::new(15.0, 15.0, -1.0), 5.1, 22.0).unwrap(),
        );
        let why = refused_unchanged_or_returned(k, &mut b, &[round], vec![wider]);
        (b, why)
    }

    /// The cube's side x = 20, tangent to the round, moved into the body by 0.1, the
    /// operation run with `fixes`.
    fn side_moved_into_its_round(
        k: &mut Kernel,
        fixes: UpstreamFixes,
    ) -> (Brep, Option<OffsetFailure>) {
        let mut b = cube_rounded_r5(k);
        k.fixes = fixes;
        let side = face_on_x(k, &b, 20.0);
        let moved = Surface::from(Plane::from_normal(Vec3::new(19.9, 0.0, 0.0), Vec3::X));
        let why = refused_unchanged_or_returned(k, &mut b, &[side], vec![moved]);
        (b, why)
    }

    /// Each of `wants` is a vertex of `b`, within the input's tolerance 1e-5 (the mated
    /// edges are intersections of the extended surfaces, within the B-rep's tolerance; a
    /// vertex's own tolerance grows with the fixes on, so it would let a stray vertex pass).
    fn assert_vertices_at(b: &Brep, wants: &[Point3]) {
        use crate::topology::vertex;
        let points: Vec<Point3> = b
            .vertices()
            .ids()
            .map(|v| vertex::point(b, v).unwrap())
            .collect();
        for want in wants {
            assert!(
                points.iter().any(|p| p.distance(*want) <= 1e-5),
                "no vertex at {want:?} in {points:?}"
            );
        }
    }

    /// The round moved out. The side planes, tangent to the round, cut the r 5.1 cylinder
    /// `w = √(5.1² − 5²) ≈ 1.005` either side of their old tangent lines; the tangent edges
    /// are met on the round's side, at (20, 15 + w) and (15 + w, 20), and the arcs end
    /// there. The body is the cube with its corner cut by the r 5.1 circle, `20 (375 + A)`,
    /// `A` the part of the corner square [15, 20]² inside the circle.
    #[test]
    fn tangent_edges_a_round_moved_out_has_its_closed_form_volume() {
        for (set, fixes) in tangent_edge_fixes().into_iter().enumerate() {
            let mut k = Kernel::default();
            let (mut b, why) = round_moved_out(&mut k, fixes);
            assert_eq!(why, None, "fix set {set}");
            let r = 5.1_f64;
            let w = (r * r - 25.0).sqrt();
            let p = Point3::new;
            let ends = [0.0, 20.0].map(|z| [p(20.0, 15.0 + w, z), p(15.0 + w, 20.0, z)]);
            assert_vertices_at(&b, ends.as_flattened());
            let inside = 5.0 * w + quarter_disc_area(r, 5.0) - quarter_disc_area(r, w);
            let want = 20.0 * (375.0 + inside);
            let (v, manifold) = volume_and_manifold(&k, &mut b);
            assert!(
                manifold && (v - want).abs() <= 1e-6 * want,
                "fix set {set}: {v} vs {want}"
            );
        }
    }

    /// The side moved into its round: the plane x = 19.9 cuts the round r 5 at
    /// `y = 15 ± √0.99`; the tangent edge is met on the round's own face, at
    /// (19.9, 15 + √0.99), and the round's arcs end there. The body:
    /// `20 (19.9 · 20 − 4.9 · 5 + ∫₀^4.9 √(25 − u²) du)`.
    #[test]
    fn tangent_edges_a_side_moved_into_its_round_has_its_closed_form_volume() {
        for (set, fixes) in tangent_edge_fixes().into_iter().enumerate() {
            let mut k = Kernel::default();
            let (mut b, why) = side_moved_into_its_round(&mut k, fixes);
            assert_eq!(why, None, "fix set {set}");
            let y = 15.0 + 0.99_f64.sqrt();
            assert_vertices_at(&b, &[0.0, 20.0].map(|z| Point3::new(19.9, y, z)));
            let want = 20.0 * (19.9 * 20.0 - 4.9 * 5.0 + quarter_disc_area(5.0, 4.9));
            let (v, manifold) = volume_and_manifold(&k, &mut b);
            assert!(
                manifold && (v - want).abs() <= 1e-6 * want,
                "fix set {set}: {v} vs {want}"
            );
        }
    }

    /// solidcraft#13721 (partial round, also #13718): both R = 2.3 and R = 2.05 go
    /// through `local_operation` via `refused_unchanged_or_returned`, with the default
    /// and all fix sets. This is the seam-free counterpart of the full-turn regression.
    /// The 10 mm cube's round r 2 about (8, 8) given a wider coaxial cylinder `R`. The sides
    /// x = 10 and y = 10 cut it at 8 ± w, w = √(R² − 4); only 8 + w is on the corner's side
    /// (the corner square [8, 10]²). The tangent edges are met there, at (10, 8 + w) and
    /// (8 + w, 10), and the arcs that end the new round at the top and bottom end at those
    /// vertices: ten vertices in all. The body is the cube with its corner cut by the
    /// circle R: `10 (96 + A)`, `A` the part of the corner square inside the circle. The
    /// new round faces out as the old one did, its outer loop running the surface's way:
    /// the cylinder's domain middle is across the axis, where its normal opposes the old
    /// round's (with every fix on, the face's UV trims are checked and its volume read on
    /// them, so a round turned inside out is refused).
    #[test]
    fn tangent_edges_a_round_given_a_wider_coaxial_cylinder_meets_its_sides_on_the_corner_side() {
        use crate::primitive::api_primitives as ap;
        for (radius, fixes) in [2.3_f64, 2.05]
            .into_iter()
            .flat_map(|r| tangent_edge_fixes().map(|f| (r, f)))
        {
            let mut k = Kernel::default();
            let (mut b, round) = box_rounded_r2(&mut k);
            k.fixes = fixes;
            let s = Surface::from(
                ap::create_cylinder_surface(&k, Point3::new(8.0, 8.0, -1.0), radius, 12.0).unwrap(),
            );
            let why = refused_unchanged_or_returned(&mut k, &mut b, &[round], vec![s]);
            assert_eq!(why, None, "{radius}");
            let w = (radius * radius - 4.0).sqrt();
            let p = Point3::new;
            let ends = [0.0, 10.0].map(|z| [p(10.0, 8.0 + w, z), p(8.0 + w, 10.0, z)]);
            assert_vertices_at(&b, ends.as_flattened());
            assert_eq!(b.vertices().ids().count(), 10, "{radius}");
            let inside = 2.0 * w + quarter_disc_area(radius, 2.0) - quarter_disc_area(radius, w);
            let want = 10.0 * (96.0 + inside);
            let (v, manifold) = volume_and_manifold(&k, &mut b);
            assert!(
                manifold && (v - want).abs() <= 1e-6 * want,
                "{radius}: {v} vs {want}"
            );
            let round = curved_face(&b);
            let outer = face_ops::loops(&b, round, false, None).unwrap()[0];
            let along = crate::topology::face::p3::compute_loop_orientation(
                &k, &mut b, round, outer, None, false,
            );
            let same = crate::nurbs::b_spline_surface_n_lib::p2::OrientType::Same;
            assert_eq!(along.unwrap(), same, "{radius}");
        }
    }

    /// The same side moved out by 0.1: the plane x = 20.1 passes the round, which bends
    /// away from it, so no extension makes them meet: their edge is apart
    /// (`LocalReach::apart`, adding nothing to the reach). The side and the round stay
    /// parallel along their edge, 0.1 apart, so the step walls (the WR-530 addendum) build
    /// the 0.1 wall between them: a sound solid that adds the side's 15 x 20 planar part
    /// times 0.1 to the rounded cube, 8000 - 20 (25 - 25 pi / 4) + 30. (Before the step
    /// walls were always on, the straight bridge across the offset loop's gap was not
    /// established and the operation was refused.)
    #[test]
    fn a_side_moved_off_its_round_gets_a_step_wall() {
        use crate::topology::brep::validation::{check_brep, CheckLevel};
        let mut k = Kernel::default();
        let mut b = cube_rounded_r5(&mut k);
        let side = face_on_x(&k, &b, 20.0);
        let moved = Surface::from(Plane::from_normal(Vec3::new(20.1, 0.0, 0.0), Vec3::X));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[side], vec![moved]);
        assert_eq!(why, None);
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        let want = 8000.0 - 20.0 * (25.0 - 25.0 * crate::math::PI / 4.0) + 0.1 * 15.0 * 20.0;
        assert!(manifold && (v - want).abs() <= 1e-9 * want, "{v} vs {want}");
        // and the body built is clean at check level 2
        b.use_arena_naming().unwrap();
        let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .lines();
        assert!(lines.is_empty(), "{lines:?}");
    }

    /// A 60 x 40 x 20 block whose top is imprinted along x = 30, and its top piece x < 30.
    fn split_block_piece(k: &mut Kernel) -> (Brep, FaceId) {
        use crate::boolean::api_brep::boolean_with_options;
        use crate::boolean::merge::MergeOptions;
        use crate::geom::a_object::BooleanOperation;
        let block = create_box(k, Point3::ZERO, 60.0, 40.0, 20.0).unwrap();
        let cutter = create_box(k, Point3::new(30.0, -1.0, 10.0), 60.0, 42.0, 20.0).unwrap();
        let mut b = boolean_with_options(
            k,
            block,
            cutter,
            BooleanOperation::Imprint,
            MergeOptions::default(),
        )
        .unwrap()
        .result;
        b.refresh_cached_topology();
        let piece = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let face = b.face(f).unwrap();
                let s = face.surface.as_ref().unwrap();
                let p = s
                    .evaluate_point(k, face.uv_domain.evaluate(0.5, 0.5))
                    .unwrap();
                matches!(s.kind(), SurfaceKind::Plane(_)) && (p.z - 20.0).abs() < 1e-9 && p.x < 30.0
            })
            .unwrap();
        (b, piece)
    }

    /// A tangent pair of equal curvature: the split block's piece x < 30 raised 1. The two
    /// pieces' planes stay parallel and 1 apart: they meet nowhere, so their edge is apart
    /// (`LocalReach::apart`, adding nothing to the reach). The piece is given a plane
    /// parametrised otherwise than its own (the local operation lifts its edges by their
    /// UV), so the step walls, which build the wall from the piece's own plane offset
    /// (`wr_530_local_operation_step_walls`), do not close the body: it is refused as not
    /// sound.
    #[test]
    fn a_coplanar_neighbour_raised_off_its_twin_is_refused_as_not_sound() {
        let mut k = Kernel::default();
        let (mut b, piece) = split_block_piece(&mut k);
        let raised = Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 21.0), Vec3::Z));
        let why = refused_unchanged_or_returned(&mut k, &mut b, &[piece], vec![raised]);
        assert!(
            matches!(why, Some(OffsetFailure::Unsound { .. })),
            "{why:?}"
        );
    }

    /// #30176: a 40 × 40 × 25 block's four sides given the planes leaning in 0.8 per unit of
    /// height about its bottom edges meet in one point, (20, 20, 25), the top's middle: every
    /// edge of the top is cut by both its neighbours only there. The top closes to nothing
    /// and the block is a pyramid, 40² × 25 / 3 = 13333.333333333.
    #[test]
    fn a_block_whose_four_sides_lean_in_to_one_point_closes_its_top_to_a_pyramid() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 40.0, 40.0, 25.0).unwrap();
        let n = (1.0_f64 + 0.64).sqrt();
        // (side's mid point, a point on its leaning plane, that plane's outward normal)
        let sides = [
            (
                [0.0, 20.0, 12.5],
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(-1.0 / n, 0.0, 0.8 / n),
            ),
            (
                [40.0, 20.0, 12.5],
                Vec3::new(40.0, 0.0, 0.0),
                Vec3::new(1.0 / n, 0.0, 0.8 / n),
            ),
            (
                [20.0, 0.0, 12.5],
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, -1.0 / n, 0.8 / n),
            ),
            (
                [20.0, 40.0, 12.5],
                Vec3::new(0.0, 40.0, 0.0),
                Vec3::new(0.0, 1.0 / n, 0.8 / n),
            ),
        ];
        let mut faces = Vec::new();
        let mut planes = Vec::new();
        for (mid, origin, normal) in sides {
            let f = bp1::faces(&b, None)
                .unwrap()
                .into_iter()
                .find(|&f| {
                    let s = face_ops::surface(&b, f).unwrap().unwrap();
                    let p = s
                        .evaluate_point(
                            &k,
                            s.natural_uv_domain_with_nurb(&k)
                                .unwrap()
                                .evaluate(0.5, 0.5),
                        )
                        .unwrap();
                    (p.x - mid[0]).abs() < 1e-9
                        && (p.y - mid[1]).abs() < 1e-9
                        && (p.z - mid[2]).abs() < 1e-9
                })
                .unwrap();
            faces.push(f);
            planes.push(Surface::from(Plane::from_normal(origin, normal)));
        }
        with_notifications(&mut b, |b, notes| {
            local_operation(&mut k, b, &faces, planes, notes)
        })
        .unwrap();
        let (v, manifold) = volume_and_manifold(&k, &mut b);
        let want = 40.0 * 40.0 * 25.0 / 3.0;
        assert!(manifold && (v - want).abs() <= 1e-9 * want, "{v}");
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 5);
    }

    /// #22804: moving the flat face of a half-torus outward (across the torus's `v = 0°`
    /// tube seam) and inward builds a clean 2-face manifold solid at the exact Pappus
    /// volume, for both upper (`z ≥ 0`) and lower (`z ≤ 0`) half-tori.
    #[test]
    fn a_half_toruss_flat_face_moves_outward_across_the_tube_seam() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::offset::offset_faces::OffsetFacesExecutive;
        use crate::primitive::api_primitives::create_torus;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let (major, minor) = (15.0_f64, 4.0_f64);
        let pi = crate::math::PI;
        let expected_volume = |d: f64| -> f64 {
            let half = pi * pi * major * minor * minor;
            let slice = 2.0
                * pi
                * major
                * (d * (minor * minor - d * d).sqrt() + minor * minor * det::asin(d / minor));
            half + slice
        };

        for (cut_z, distance) in [(-5.0, 2.0), (-5.0, -2.0), (0.0, 2.0)] {
            let mut k = Kernel::default();
            let torus = create_torus(&mut k, Point3::ZERO, major, minor).unwrap();
            let box_cut =
                create_box(&mut k, Point3::new(-20.0, -20.0, cut_z), 40.0, 40.0, 5.0).unwrap();
            let mut b = boolean_difference(&mut k, torus, box_cut).unwrap();
            let flat = bp1::faces(&b, None)
                .unwrap()
                .into_iter()
                .find(|&f| {
                    matches!(
                        b.face(f).unwrap().surface.as_ref().unwrap().kind(),
                        SurfaceKind::Plane(_)
                    )
                })
                .unwrap();

            OffsetFacesExecutive::new()
                .offset_faces(&mut k, &mut b, &[flat], distance)
                .unwrap_or_else(|e| panic!("cut_z={cut_z}, distance={distance}: {e:?}"));

            assert_eq!(bp1::faces(&b, None).unwrap().len(), 2);
            let (v, manifold) = volume_and_manifold(&k, &mut b);
            let want = expected_volume(distance);
            assert!(
                manifold && (v - want).abs() < 1e-3,
                "cut_z={cut_z}, distance={distance}: manifold={manifold}, {v} vs {want}"
            );
            b.use_arena_naming().unwrap();
            let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
                .unwrap()
                .lines();
            assert!(
                lines.is_empty(),
                "cut_z={cut_z}, distance={distance}: {lines:?}"
            );
        }
    }

    /// solidcore#3472: the cone a face is moved onto is taken as its own cone moved along
    /// its axis to the apex only where that moved cone lies on it over the face's whole
    /// domain, on its own nappe. A cone of radii 4 and 2 over a height of 2 (semi-angle 45°)
    /// moved 2.9 toward its axis passes its apex (`2 − 2.9 cos 45° < 0`): its offset is
    /// that moved cone, and is taken. The same offset turned by 1e-4 about the line through
    /// its apex along the face's seam direction is not that cone: a point of the face a
    /// quarter turn from the seam, about 4.2 from the apex along the cone (radius 3, 3
    /// along the axis), lies about 4e-4 off it (more than 100 times the tolerance). At the
    /// seam and half a turn from it the turn moves the cone along itself, so the points
    /// there stay on it to about 1e-8, within the tolerance 1e-6, though the cone between
    /// them does not.
    #[test]
    fn a_cone_turned_off_the_moved_cone_between_the_seam_and_its_opposite_is_not_taken() {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let tolerance = 1e-6;
        let own =
            Cone::create_canonical(&k, &Axis2Placement::IDENTITY, 4.0, 2.0, 2.0, false, false)
                .unwrap();
        let own = Surface::from(own);
        let face_domain = own.natural_uv_domain_with_nurb(&k).unwrap();
        let SurfaceKind::Cone(cone) = own.kind() else {
            panic!("not a cone");
        };
        let offset = cone
            .create_offset_surface(&k, -2.9, tolerance)
            .unwrap()
            .unwrap();
        let apex = offset.apex(&k).unwrap().point;
        let offset = Surface::from(offset);
        assert!(
            !face_domain
                .is_contained_by(&offset.natural_uv_domain_with_nurb(&k).unwrap(), EFF_ZERO),
            "the offset passes its apex inside the face"
        );
        assert!(
            moved_cone_past_its_apex(&k, &own, &offset, &face_domain, tolerance, false)
                .unwrap()
                .is_some(),
            "the offset is the moved cone"
        );
        // the seam's direction from the axis, the line the offset is turned about
        let seam = own
            .evaluate_point(&k, face_domain.evaluate(0.0, 0.5))
            .unwrap();
        let along = Vec3::new(seam.x, seam.y, 0.0).unitize().unwrap();
        let (sin, cos) = (det::sin(1e-4), det::cos(1e-4));
        // a turn by 1e-4 about `along`, through the apex: `x ↦ apex + R (x − apex)`
        let turn = |v: Vec3| {
            along * along.dot(v) + (v - along * along.dot(v)) * cos + along.cross(v) * sin
        };
        let origin = apex - turn(apex - Point3::ZERO);
        let placement = Axis2Placement::new(origin, turn(Vec3::X), turn(Vec3::Y));
        let mut turned = offset.clone();
        turned.transform(&k, &placement, None).unwrap();
        // how far the moved cone is from the turned one (all of it, not its truncated domain)
        let moved = moved_cone_past_its_apex(&k, &own, &offset, &face_domain, tolerance, false)
            .unwrap()
            .unwrap();
        let cone = AnalyticSupport::of(&turned).unwrap().implicit();
        let off = |s: f64| {
            cone.distance(
                moved
                    .evaluate_point(&k, face_domain.evaluate(s, 0.5))
                    .unwrap(),
            )
        };
        for s in [0.0, 0.5, 1.0] {
            assert!(
                off(s) <= tolerance,
                "at the seam or opposite it ({s}): {}",
                off(s)
            );
        }
        let off = off(0.25);
        assert!(off > 100.0 * tolerance, "a quarter turn on: {off}");
        assert!(
            moved_cone_past_its_apex(&k, &own, &turned, &face_domain, tolerance, false)
                .unwrap()
                .is_none(),
            "the turned cone is taken as the moved one, {off} off it a quarter turn on"
        );
    }

    /// #32420 (review): the endpoint test at the apex counts its rounding. The point
    /// `(1e-8, 7e-9, 3e-9) / 0.7071067811865476` lies farther from the origin than the
    /// tolerance by less than its rounding, where the rounded distance equals the tolerance.
    #[test]
    fn a_point_past_the_tolerance_by_less_than_its_rounding_is_not_within_it() {
        let (h, w) = (
            Vec3::new(1e-8, 7e-9, 3e-9),
            core::f64::consts::FRAC_1_SQRT_2,
        );
        let tolerance = 1.777_638_883_463_117_5e-8;
        assert!(
            (h * (1.0 / w)).length() <= tolerance,
            "the rounded distance"
        );
        let within =
            |rounding, tolerance| certified_within(h, w, Point3::ZERO, rounding, tolerance);
        assert!(!within((0.0, 0.0), tolerance));
        assert!(within((0.0, 0.0), tolerance * (1.0 + 1e-12)));
        // the net's own rounding, in the coordinates and in the weight
        assert!(!within((1e-12, 0.0), tolerance * (1.0 + 1e-12)));
        assert!(!within((0.0, 1e-6), tolerance * (1.0 + 1e-12)));
        assert!(!within((0.0, 1.0), 1.0), "a weight that may be negative");
        assert!(!certified_within(
            h,
            f64::NAN,
            Point3::ZERO,
            (0.0, 0.0),
            1.0
        ));
    }

    /// solidcore#3472 (review): the moved cone is taken only where each of the face's
    /// parameters keeps its point, `own`'s point there moved by the shift along the axis. It
    /// is built over the face's own sweep (#31521), so on a cone that sweeps less than a full
    /// turn (a profile revolved by 90°) each does, and it is taken as on a full turn.
    #[test]
    fn a_part_cone_moved_past_its_apex_is_taken_where_its_parameters_keep_their_points() {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let tolerance = 1e-6;
        let mut cone = Cone::new_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            4.0,
            2.0,
            0.0,
            90.0,
            2.0,
            false,
            false,
            false,
        );
        cone.make_nurb(&k).unwrap();
        let axis = cone.rev.position.z_axis();
        let own = Surface::from(cone.clone());
        let face_domain = own.natural_uv_domain_with_nurb(&k).unwrap();
        let offset = cone
            .create_offset_surface(&k, -2.9, tolerance)
            .unwrap()
            .unwrap();
        let shift = (offset.apex(&k).unwrap().point - cone.apex(&k).unwrap().point).dot(axis);
        let offset = Surface::from(offset);
        let moved =
            moved_cone_past_its_apex(&k, &own, &offset, &face_domain, tolerance, false).unwrap();
        let moved = moved.expect("the part cone's moved cone is not taken");
        for (s, t) in [(0.0, 0.5), (0.5, 0.5), (1.0, 0.0), (1.0, 1.0)] {
            let uv = face_domain.evaluate(s, t);
            let at = moved.evaluate_point(&k, uv).unwrap();
            let want = own.evaluate_point(&k, uv).unwrap() + shift * axis;
            assert!(
                at.distance(want) <= tolerance,
                "at {uv:?} the moved cone is {} from the face's point moved by {shift}",
                at.distance(want)
            );
        }
    }

    /// solidcraft#32347: `Meridian::of` accepts coaxial analytic surfaces whose fitted frames
    /// carry coordinate-ULP tilt within `ang_tol` (such as a chamfer cone or small top plane
    /// far from the origin), computes the plane's height where it meets the axis without
    /// amplifying a far plane origin by the axis tilt, and rejects genuinely tilted surfaces.
    #[test]
    fn issue_32347_meridian_accepts_ulp_tilt_and_rejects_genuinely_tilted_surface() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::surface::cone::Cone;

        let origin = Point3::new(100_000.0, -200_000.0, 50_026.0);
        let tilt = 7.275_957_614_170_191e-12_f64;
        let tilted_axis = Vec3::new(0.0, -tilt, 1.0).unitize().unwrap();
        let tol = 1e-6;
        let ang_tol = (tol / 36.0_f64).clamp(EFF_ZERO, EFF_ZERO_SQRT);

        // Exact plane anchored far from the axis (at (0, 0, 50030)): its height along the
        // slightly tilted axis is still 4.0, not shifted by 200_000 * tilt = 1.45e-6.
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 50_030.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        let m_plane = Meridian::of(&plane, origin, tilted_axis, tol, ang_tol).unwrap();
        assert!(
            (m_plane.c - 4.0).abs() < 1e-12,
            "plane height={}",
            m_plane.c
        );

        // Coaxial cylinder with exact Z axis is accepted against the ULP-tilted cone axis.
        let cyl = Surface::from(Cone::new_cylinder_bounded(
            Point3::new(100_000.0, -200_000.0, 50_000.0),
            Vec3::X,
            Vec3::Y,
            20.0,
            0.0,
            360.0,
            30.0,
            false,
            false,
            false,
        ));
        let m_cyl = Meridian::of(&cyl, origin, tilted_axis, tol, ang_tol).unwrap();
        assert!((m_cyl.c - 20.0).abs() < 1e-12, "cyl r={}", m_cyl.c);

        // Negative control: a plane genuinely tilted by 1e-4 rad (> ang_tol) is rejected.
        let tilted_y = Vec3::new(0.0, 1.0, 1e-4).unitize().unwrap();
        let bad_plane = Surface::from(Plane::new(
            Point3::new(100_000.0, -200_000.0, 50_030.0),
            Vec3::X,
            tilted_y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        assert!(Meridian::of(&bad_plane, origin, Vec3::Z, tol, ang_tol).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
