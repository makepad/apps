
    use super::*;

    /// A drop onto a candidate curve that stopped proves nothing: no sharp curve is then a
    /// named stop, never the refusal (#15034 rule 5).
    #[test]
    fn no_sharp_curve_is_refused_only_when_every_drop_converged() {
        let undecided = no_sharp_curve(true);
        assert_eq!(
            undecided.blend_failure(),
            Some(&BlendFailure::RemovalStopped(
                RemovalStop::SharpCurveNotDecided
            ))
        );
        assert!(!undecided.is_defect() && !undecided.is_refusal());
        let refused = no_sharp_curve(false);
        assert_eq!(
            refused.blend_failure(),
            Some(&BlendFailure::RemovalRefused(R::TangentSurfacesDoNotMeet))
        );
        assert!(refused.is_refusal() && !refused.is_defect());
        assert_eq!(undecided.upstream_status(), refused.upstream_status());
    }

    /// A curved seam with no crossing found is not proved to stop short of the sharp edge:
    /// a named stop, never a refusal.
    #[test]
    fn a_curved_seam_without_a_crossing_is_a_named_stop() {
        let e = curved_seam_without_crossing();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::RemovalStopped(
                RemovalStop::SeamContinuationNotFound
            ))
        );
        assert!(!e.is_defect() && !e.is_refusal());
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A removal whose face is already gone (an earlier call of the same removal took it)
    /// names the missing face to delete, as upstream's `NER` (`SM_ERR_NULL_POINTER`): the
    /// public `remove_face` reaches it, so it is not a defect.
    #[test]
    fn a_removal_without_its_face_names_it() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let mut removal = RingFilletRemoval::new(FaceId::from_index(0), 1e-6);
        removal.face_to_delete = None;
        let e = removal.collect_ring_topology(&k, &mut b).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::RemovalInputMissing(
                RemovalInput::FaceToDelete
            ))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert!(!e.is_defect() && !e.is_refusal());
    }

    /// A cylinder (radius 5, height 10) without UV trim curves, its kernel and its wall.
    fn trimless_cylinder() -> (Kernel, Brep, FaceId) {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0)
                .unwrap();
        let uses: Vec<EdgeuseId> = b.edgeuses().ids().collect();
        for eu in uses {
            let rec = b.edgeuse_mut(eu).unwrap();
            rec.uv_trim_curve = None;
            rec.drop_curve_fail = None;
        }
        let wall = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = crate::topology::face::p2::surface(&b, f).unwrap().unwrap();
                !s.is_kind_of(Plane::TYPE).unwrap()
            })
            .unwrap();
        b.set_editing_enabled(true);
        (k, b, wall)
    }

    fn trimmed_uses(b: &Brep) -> Vec<EdgeuseId> {
        b.edgeuses()
            .ids()
            .filter(|&eu| b.edgeuse(eu).unwrap().uv_trim_curve.is_some())
            .collect()
    }

    /// The cylinder's wall is bounded as a ring chamfer (asking makes UV trim curves on the
    /// B-rep asked), and the ring removal refuses it for its neighbours.
    #[test]
    fn a_cylinders_wall_is_bounded_as_a_ring_chamfer_but_has_no_coaxial_neighbours() {
        let (k, b, wall) = trimless_cylinder();
        assert!(trimmed_uses(&b).is_empty());
        let mut asked = b.clone_standing_for_self().unwrap();
        assert!(!RingFilletRemoval::is_ring(&k, &mut asked, Some(wall), TANGENCY_TOL_DEG).unwrap());
        assert!(
            RingFilletRemoval::bounded_as_ring(&k, &mut asked, Some(wall), RingRails::Chamfer)
                .unwrap()
        );
        assert!(!trimmed_uses(&asked).is_empty());

        let mut asked = b.clone_standing_for_self().unwrap();
        let mut removal = RingFilletRemoval::new(wall, 1e-6).for_rails(RingRails::Chamfer);
        let refusal = removal.plan(&k, &mut asked).unwrap_err();
        assert_eq!(
            refusal.blend_failure(),
            Some(&BlendFailure::RemovalRefused(
                R::ChamferNeighboursNotCoaxial
            ))
        );
        assert!(!trimmed_uses(&asked).is_empty());

        // decided on the copy: no plan, and the B-rep the copy stands for is not touched
        let mut scratch = b.clone_standing_for_self().unwrap();
        let planned = RingFilletRemoval::planned_chamfer(&k, &mut scratch, wall, 1e-6).unwrap();
        assert!(planned.is_none());
        assert!(trimmed_uses(&b).is_empty());
    }

    #[test]
    fn a_refused_direct_ring_chamfer_does_not_add_planning_trims() {
        let (mut k, mut b, wall) = trimless_cylinder();
        let faces = b.face_list().to_vec();
        let edges = b.edge_list().to_vec();
        let vertices = b.vertex_list().to_vec();
        let shells = crate::topology::brep::p1::shells(&mut k, &b, None).unwrap();
        let mut removal = RingFilletRemoval::new(wall, 1e-6).for_rails(RingRails::Chamfer);
        let refusal = removal.remove_face(&mut k, &mut b).unwrap_err();
        assert_eq!(
            refusal.blend_failure(),
            Some(&BlendFailure::RemovalRefused(
                R::ChamferNeighboursNotCoaxial
            ))
        );
        assert_eq!(b.face_list(), faces);
        assert_eq!(b.edge_list(), edges);
        assert_eq!(b.vertex_list(), vertices);
        assert_eq!(
            crate::topology::brep::p1::shells(&mut k, &b, None).unwrap(),
            shells
        );
        assert!(trimmed_uses(&b).is_empty());
    }

    /// As `nurb_fillet.smb` face 7: closed rails, not tangent, no ring chamfer. It gets the
    /// four-sided removal's refusal and UV trim curves, none made by the ring test.
    #[test]
    fn a_closed_face_that_is_no_ring_chamfer_is_refused_as_the_four_sided_removal_refuses_it() {
        let (mut k4, mut four_sided, wall4) = trimless_cylinder();
        let tol = crate::topology::face::p2::tolerance(&four_sided, wall4).unwrap();
        let expected = crate::blend::fillet_removal::FilletRemoval::new(wall4, tol)
            .remove_face(&mut k4, &mut four_sided)
            .unwrap_err();
        four_sided.refresh_cached_topology();

        let (mut k, mut b, wall) = trimless_cylinder();
        assert_eq!(wall, wall4);
        let refusal = crate::blend::fillet_removal::delete_fillet_face(&mut k, &mut b, wall, None)
            .unwrap_err();

        assert!(refusal.is_refusal() && !refusal.is_defect());
        assert_eq!(refusal.blend_failure(), expected.blend_failure());
        assert_ne!(
            refusal.blend_failure(),
            Some(&BlendFailure::RemovalRefused(
                R::ChamferNeighboursNotCoaxial
            ))
        );
        assert_eq!(trimmed_uses(&b), trimmed_uses(&four_sided));
        let count = |b: &Brep| {
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len(),
            )
        };
        assert_eq!(count(&b), count(&four_sided));
    }

    /// A cylinder (r 20) intersected with a cone (r 66 at z 0 to r 11 at z 15), and the cone's
    /// face: a ring chamfer (9.3 wide), apex `(20, 15)`, whose top (r 11) does not reach the
    /// apex circle.
    fn boss_with_a_chamfer_past_its_top() -> (Kernel, Brep, FaceId) {
        let mut k = Kernel::default();
        let cylinder =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 20.0, 20.0)
                .unwrap();
        let cone =
            crate::primitive::api_primitives::create_cone(&mut k, Point3::ZERO, 66.0, 11.0, 15.0)
                .unwrap();
        let mut b = crate::boolean::api_brep::boolean_intersection(&mut k, cylinder, cone).unwrap();
        let chamfer = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = crate::topology::face::p2::surface(&b, f).unwrap().unwrap();
                let top = crate::topology::face::p4::edges(&b, f, None, false, None)
                    .unwrap()
                    .into_iter()
                    .filter_map(|e| edge::start_vertex(&b, e).unwrap())
                    .any(|v| (vertex::point(&b, v).unwrap().z - 15.0).abs() < 1e-6);
                top && !s.is_kind_of(Plane::TYPE).unwrap()
            })
            .unwrap();
        b.set_editing_enabled(true);
        (k, b, chamfer)
    }

    /// The chamfer's retained supports meet beyond their trimmed domains at r 20, z 15.
    #[test]
    fn a_ring_chamfer_continues_its_supports_to_the_sharp_circle() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};

        // premises: a ring chamfer, apex (20, 15); the four-sided removal refuses it otherwise
        let (k, b, chamfer) = boss_with_a_chamfer_past_its_top();
        let tol = crate::topology::face::p2::tolerance(&b, chamfer).unwrap();
        let mut asked = b.clone_standing_for_self().unwrap();
        let classified = RingFilletRemoval::ring_chamfer(&k, &mut asked, chamfer, tol)
            .unwrap()
            .unwrap();
        let [r, z] = classified.apex.unwrap();
        assert!(
            (r - 20.0).abs() < 1e-9 && (z - 15.0).abs() < 1e-9,
            "{r} {z}"
        );
        let (mut k4, mut four_sided, chamfer4) = boss_with_a_chamfer_past_its_top();
        assert_eq!(chamfer, chamfer4);
        let four_sided_refusal = crate::blend::fillet_removal::FilletRemoval::new(chamfer4, tol)
            .remove_face(&mut k4, &mut four_sided)
            .unwrap_err();
        assert!(four_sided_refusal.is_refusal());
        assert_ne!(
            four_sided_refusal.blend_failure(),
            Some(&BlendFailure::RemovalRefused(R::TangentSurfacesDoNotMeet))
        );

        let (mut k, mut b, chamfer) = boss_with_a_chamfer_past_its_top();
        crate::blend::fillet_removal::delete_fillet_face(&mut k, &mut b, chamfer, None).unwrap();
        // The native B-rep also has the oppositely oriented shell of the infinite region.
        let shells = crate::topology::brep::p1::shells(&mut k, &b, None).unwrap();
        assert_eq!(shells.len(), 2);
        let material_shells: Vec<_> = shells
            .into_iter()
            .filter(|&id| shell::shell_region(&b, id).unwrap() != b.infinite_region())
            .collect();
        assert_eq!(
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len(),
                material_shells.len(),
            ),
            (3, 3, 2, 1)
        );
        let shell = b.shell(material_shells[0]).unwrap();
        assert_eq!(shell.get_faceuses().unwrap().len(), 3);
        assert!(shell.is_closed(&b, material_shells[0]).unwrap());
        let mates = shell.mated_shells(&mut k, &b).unwrap();
        assert_eq!(mates.len(), 1);
        assert_eq!(
            shell::shell_region(&b, mates[0]).unwrap(),
            b.infinite_region()
        );
        let cylinders = b.face_list().iter().filter(|&&face| {
            matches!(face_surface(&b, face).unwrap().kind(), SurfaceKind::Cone(c) if c.is_cylinder_class())
        });
        assert_eq!(cylinders.count(), 1);
        let attrs = PropertyAttributes {
            store: &AttributeStore::default(),
            key_of: &|_| ObjectKey(0),
        };
        let measured = brep_volume(&k, &mut b, 1e-8, &attrs).unwrap();
        let expected = 20.0 * 20.0 * 15.0 * PI;
        assert!(
            (measured - expected).abs() < 1e-5,
            "{measured} vs {expected}"
        );
    }

    #[test]
    fn cancelling_a_planned_ring_chamfer_keeps_the_input_topology() {
        let (mut k, mut b, chamfer) = boss_with_a_chamfer_past_its_top();
        let tol = crate::topology::face::p2::tolerance(&b, chamfer).unwrap();
        let mut scratch = b.clone_standing_for_self().unwrap();
        let plan = RingFilletRemoval::planned_chamfer(&k, &mut scratch, chamfer, tol)
            .unwrap()
            .unwrap();
        assert!(plan.0.opened_chamfer_supports);
        let faces = b.face_list().to_vec();
        let edges = b.edge_list().to_vec();
        let trims = trimmed_uses(&b);
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        assert!(matches!(
            plan.remove(&mut k, &mut b),
            Err(SolidError::Cancelled { .. })
        ));
        assert_eq!(b.face_list(), faces);
        assert_eq!(b.edge_list(), edges);
        assert_eq!(trimmed_uses(&b), trims);
    }

    #[test]
    fn a_direct_ring_chamfer_removal_only_publishes_committed_edits() {
        use crate::geom::context::NotifyCallback;
        use crate::geom::object::ObjectRef;
        use crate::kernel::CancelToken;
        use crate::topology::brep::p3::{notify_serial, topology_ref};
        use crate::topology::topology::TrackTopologyChanges;
        use crate::topology::BrepId;
        use std::sync::{Arc, Mutex};

        #[derive(Debug)]
        struct Observer(Arc<Mutex<Vec<NotifyOperation>>>);
        impl NotifyCallback for Observer {
            fn execute(
                &mut self,
                operation: NotifyOperation,
                _caller: ObjectRef,
                _first: Option<ObjectRef>,
                _second: Option<ObjectRef>,
                _third: Option<ObjectRef>,
            ) -> Result<()> {
                self.0.lock().unwrap().push(operation);
                Ok(())
            }
        }

        // Cancel at the last poll of the same removal, after it has started editing.
        // Count on a successful run so the test needs no fixed number of solver steps.
        let mut budget = u64::MAX;
        for commit in [true, false] {
            let (mut k, mut b, chamfer) = boss_with_a_chamfer_past_its_top();
            let tol = crate::topology::face::p2::tolerance(&b, chamfer).unwrap();
            let faces = b.face_list().to_vec();
            let edges = b.edge_list().to_vec();
            let vertices = b.vertex_list().to_vec();
            let shells = crate::topology::brep::p1::shells(&mut k, &b, None).unwrap();
            let trims = trimmed_uses(&b);
            let serial = notify_serial(&mut k.context, &mut b).unwrap();
            let tracker = TrackTopologyChanges::new(
                Some(BrepId::from_index(0)),
                1,
                true,
                Some(&mut k.context),
            );
            let events = Arc::new(Mutex::new(Vec::new()));
            k.context
                .set_user_notify_callback(Some(Box::new(Observer(events.clone()))));
            let token = CancelToken::after_polls(budget);
            k.set_cancel_token(token.clone());

            let mut removal = RingFilletRemoval::new(chamfer, tol).for_rails(RingRails::Chamfer);
            let result = removal.remove_face(&mut k, &mut b);
            if commit {
                result.unwrap();
                assert!(removal.opened_chamfer_supports);
                assert_eq!(
                    (
                        b.face_list().len(),
                        b.edge_list().len(),
                        b.vertex_list().len(),
                    ),
                    (3, 3, 2)
                );
                let shells = crate::topology::brep::p1::shells(&mut k, &b, None).unwrap();
                assert_eq!(shells.len(), 2);
                for id in shells {
                    assert!(b.shell(id).unwrap().is_closed(&b, id).unwrap());
                }
                let sharp = removal.sharp_edge().unwrap();
                let vertex = edge::start_vertex(&b, sharp).unwrap().unwrap();
                let point = vertex::point(&b, vertex).unwrap();
                assert!((Vec3::new(point.x, point.y, 0.0).length() - 20.0).abs() <= tol);
                assert!((point.z - 15.0).abs() <= tol);
                assert!(tracker
                    .rm_list()
                    .contains(&topology_ref(serial, EntityRef::Face(chamfer)).key));
                assert!(events.lock().unwrap().contains(&NotifyOperation::PreEdit));
                budget = token.polls().unwrap();
            } else {
                assert!(
                    matches!(result, Err(SolidError::Cancelled { .. })),
                    "{result:?}"
                );
                assert_eq!(b.face_list(), faces);
                assert_eq!(b.edge_list(), edges);
                assert_eq!(b.vertex_list(), vertices);
                assert_eq!(
                    crate::topology::brep::p1::shells(&mut k, &b, None).unwrap(),
                    shells
                );
                assert_eq!(trimmed_uses(&b), trims);
                assert!(tracker.lists().notify_events.is_empty());
                assert!(events.lock().unwrap().is_empty());
            }
        }
    }

    /// A plate (r 20, z 0 to 10) with a drafted hole (r 3 at z -1 to r 3.2 at z 11) countersunk
    /// along `r = z - 1`: the wall (4.1 long) is shorter than the countersink and the bottom.
    fn countersunk_hole() -> (Kernel, Brep) {
        use crate::boolean::api_brep::boolean_difference;
        use crate::primitive::api_primitives::{create_cone, create_cylinder};
        let mut k = Kernel::default();
        let plate = create_cylinder(&mut k, Point3::ZERO, 20.0, 10.0).unwrap();
        let pin = create_cone(&mut k, Point3::new(0.0, 0.0, -1.0), 3.0, 3.2, 12.0).unwrap();
        let sink = create_cone(&mut k, Point3::new(0.0, 0.0, 3.0), 2.0, 10.0, 8.0).unwrap();
        let holed = boolean_difference(&mut k, plate, pin).unwrap();
        let mut b = boolean_difference(&mut k, holed, sink).unwrap();
        b.set_editing_enabled(true);
        (k, b)
    }

    /// A plate (r 20, top at z 6.5) under a drafted boss (r 5.4 at z 0, 5 at z 20) whose top
    /// is chamfered along `r = 7 - 2 (z - 6)`: the wall (0.4 long) is shorter than the chamfer
    /// and the plate's top.
    fn chamfered_boss_on_a_plate() -> (Kernel, Brep) {
        use crate::boolean::api_brep::{boolean_intersection, boolean_union};
        use crate::primitive::api_primitives::{create_cone, create_cylinder};
        let mut k = Kernel::default();
        let post = create_cone(&mut k, Point3::ZERO, 5.4, 5.0, 20.0).unwrap();
        let top = create_cone(&mut k, Point3::new(0.0, 0.0, 6.0), 7.0, 1.0, 3.0).unwrap();
        let boss = boolean_intersection(&mut k, post, top).unwrap();
        let plate = create_cylinder(&mut k, Point3::new(0.0, 0.0, 2.0), 20.0, 4.5).unwrap();
        let mut b = boolean_union(&mut k, plate, boss).unwrap();
        b.set_editing_enabled(true);
        (k, b)
    }

    fn drafted_wall(b: &Brep) -> FaceId {
        let walls: Vec<FaceId> = crate::topology::brep::p1::faces(b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| match face_surface(b, f).unwrap().kind() {
                SurfaceKind::Cone(c) => {
                    let lean = c.canonical().semi_angle_deg.abs();
                    lean > 0.1 && lean < 5.0
                }
                _ => false,
            })
            .collect();
        assert_eq!(walls.len(), 1, "{walls:?}");
        walls[0]
    }

    /// `fixture`'s drafted wall has closed rails that are not tangent, between coaxial
    /// neighbours wider than it, and is no ring chamfer: refused as the four-sided removal
    /// refuses it, the B-rep left as it was.
    fn refused_as_the_four_sided_removal_refuses_it(fixture: fn() -> (Kernel, Brep)) {
        use crate::blend::fillet_removal::{delete_fillet_face, FilletRemoval};
        let (k, b) = fixture();
        let wall = drafted_wall(&b);
        let tol = crate::topology::face::p2::tolerance(&b, wall).unwrap();
        let mut asked = b.clone_standing_for_self().unwrap();
        assert!(
            RingFilletRemoval::bounded_as_ring(&k, &mut asked, Some(wall), RingRails::Chamfer)
                .unwrap()
        );
        let axis = z_axis();
        let rails = profile_rails(&k, &mut asked, wall, &axis).unwrap();
        assert!(shorter_than_neighbours(&k, &asked, &rails, &axis, tol).unwrap());
        let classified = RingFilletRemoval::ring_chamfer(&k, &mut asked, wall, tol).unwrap();
        assert!(classified.is_none());
        let mut direct = RingFilletRemoval::new(wall, tol).for_rails(RingRails::Chamfer);
        assert_eq!(
            direct.plan(&k, &mut asked).unwrap_err().blend_failure(),
            Some(&BlendFailure::RemovalRefused(R::NotARing))
        );

        let (mut k4, mut four_sided) = fixture();
        let expected = FilletRemoval::new(wall, tol)
            .remove_face(&mut k4, &mut four_sided)
            .unwrap_err();
        let (mut k, mut b) = fixture();
        let count = |b: &Brep| {
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len(),
            )
        };
        let before = count(&b);
        let refusal = delete_fillet_face(&mut k, &mut b, wall, None).unwrap_err();
        assert_eq!(refusal.blend_failure(), expected.blend_failure());
        assert_eq!(refusal.kind(), crate::error::ErrorKind::NotARemovableFillet);
        assert_eq!(count(&b), before);
    }

    /// The apex `(-1, 0)` of the hole's wall is across the axis.
    #[test]
    fn a_hole_wall_under_a_chamfer_is_no_ring_chamfer() {
        refused_as_the_four_sided_removal_refuses_it(countersunk_hole);
    }

    /// The apex of the boss's wall, where the chamfer's cone meets z 6.5, is within the
    /// plate's top.
    #[test]
    fn a_boss_wall_under_a_chamfer_is_no_ring_chamfer() {
        refused_as_the_four_sided_removal_refuses_it(chamfered_boss_on_a_plate);
    }

    /// A ridge between the cones `r = 10 - z` and `r = z + 2`, flat at z 3.5: the flat is a
    /// plane bevel (5.5 to 6.5), a ring chamfer with apex `(6, 4)`; taken off, the ridge is sharp.
    #[test]
    fn a_plane_bevel_on_a_ridge_is_a_ring_chamfer() {
        use crate::boolean::api_brep::{boolean_difference, boolean_intersection};
        use crate::primitive::api_primitives::{create_cone, create_cylinder};
        let mut k = Kernel::default();
        let outer = create_cone(&mut k, Point3::ZERO, 10.0, 6.0, 4.0).unwrap();
        let inner = create_cone(&mut k, Point3::new(0.0, 0.0, -1.0), 1.0, 7.0, 6.0).unwrap();
        let slab = create_cylinder(&mut k, Point3::new(0.0, 0.0, -2.0), 20.0, 5.5).unwrap();
        let ridge = boolean_difference(&mut k, outer, inner).unwrap();
        let mut b = boolean_intersection(&mut k, ridge, slab).unwrap();
        b.set_editing_enabled(true);
        let flat = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let top = crate::topology::face::p4::edges(&b, f, None, false, None)
                    .unwrap()
                    .into_iter()
                    .filter_map(|e| edge::start_vertex(&b, e).unwrap())
                    .all(|v| (vertex::point(&b, v).unwrap().z - 3.5).abs() < 1e-6);
                top && face_surface(&b, f)
                    .unwrap()
                    .is_kind_of(Plane::TYPE)
                    .unwrap()
            })
            .unwrap();
        let tol = crate::topology::face::p2::tolerance(&b, flat).unwrap();
        let mut asked = b.clone_standing_for_self().unwrap();
        let classified = RingFilletRemoval::ring_chamfer(&k, &mut asked, flat, tol)
            .unwrap()
            .unwrap();
        let [r, z] = classified.apex.unwrap();
        assert!((r - 6.0).abs() < 1e-9 && (z - 4.0).abs() < 1e-9, "{r} {z}");
        let faces = b.face_list().len();
        assert!(widest_edge_tolerance(&b) <= tol);
        crate::blend::fillet_removal::delete_fillet_face(&mut k, &mut b, flat, None).unwrap();
        assert_eq!(b.face_list().len(), faces - 1);
        let after = widest_edge_tolerance(&b);
        assert!(after <= tol, "{after} {tol}");
    }

    /// A dovetail post (the cone `r = 4 + z / 2` under z 4) whose top edge is cut back to a
    /// cylinder (r 5.5), and the cylinder.
    fn dovetail_with_a_cylinder_bevel() -> (Kernel, Brep, FaceId) {
        use crate::boolean::api_brep::boolean_intersection;
        use crate::primitive::api_primitives::{create_cone, create_cylinder};
        let mut k = Kernel::default();
        let flared = create_cone(&mut k, Point3::ZERO, 4.0, 8.0, 8.0).unwrap();
        let slab = create_cylinder(&mut k, Point3::new(0.0, 0.0, -1.0), 20.0, 5.0).unwrap();
        let rod = create_cylinder(&mut k, Point3::new(0.0, 0.0, -1.0), 5.5, 9.0).unwrap();
        let post = boolean_intersection(&mut k, flared, slab).unwrap();
        let mut b = boolean_intersection(&mut k, post, rod).unwrap();
        b.set_editing_enabled(true);
        let bevel = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| match face_surface(&b, f).unwrap().kind() {
                SurfaceKind::Cone(c) => c.canonical().radius == 5.5 && c.is_cylinder(),
                _ => false,
            })
            .unwrap();
        (k, b, bevel)
    }

    /// The dovetail's cylinder bevel and the cone under it are each chamfer-like, and a
    /// cylinder beside a cone is taken for the wall: Delete Face leaves it to the four-sided
    /// removal's refusal. The ring removal asked for it takes it off, apex `(6, 4)`, and the
    /// sharp edge lies on both faces though each stopped at the bevel.
    #[test]
    fn a_cylinder_bevel_on_a_dovetail_edge_is_taken_off_only_by_the_ring_removal_itself() {
        let (k, b, bevel) = dovetail_with_a_cylinder_bevel();
        let tol = crate::topology::face::p2::tolerance(&b, bevel).unwrap();
        let mut asked = b.clone_standing_for_self().unwrap();
        let classified = RingFilletRemoval::ring_chamfer(&k, &mut asked, bevel, tol).unwrap();
        assert!(classified.is_none());
        let (mut k, mut b, bevel) = dovetail_with_a_cylinder_bevel();
        let faces = b.face_list().len();
        let refusal = crate::blend::fillet_removal::delete_fillet_face(&mut k, &mut b, bevel, None)
            .unwrap_err();
        assert_eq!(refusal.kind(), crate::error::ErrorKind::NotARemovableFillet);
        assert_eq!(b.face_list().len(), faces);

        assert!(widest_edge_tolerance(&b) <= tol);
        let mut removal = RingFilletRemoval::new(bevel, tol).for_rails(RingRails::Chamfer);
        let old: Vec<(FaceId, Extent2d)> = b
            .face_list()
            .iter()
            .map(|&f| (f, crate::topology::face::p2::uv_domain(&b, f).unwrap()))
            .collect();
        removal.remove_face(&mut k, &mut b).unwrap();
        b.refresh_cached_topology();
        for ii in 0..2 {
            let face = removal.tan_face(ii).unwrap();
            let old = old.iter().find(|(f, _)| *f == face).unwrap().1;
            let eu = edge::edgeuse_of_face(&b, removal.sharp_edge().unwrap(), Some(face))
                .unwrap()
                .unwrap();
            let uv = eu1::uv_trim_curve(&b, eu).unwrap().0.unwrap();
            let trim = uv
                .certified_bounding_box(&k, &uv.natural_interval())
                .unwrap()
                .unwrap();
            let want = old.union(&Extent2d::from_extent3d(&trim));
            let got = crate::topology::face::p2::uv_domain(&b, face).unwrap();
            assert!(
                got.is_contained_by(&want, 1e-9) && want.is_contained_by(&got, 1e-9),
                "{ii}: {got:?} {want:?}"
            );
        }
        let [r, z] = removal.apex.unwrap();
        assert!((r - 6.0).abs() < 1e-9 && (z - 4.0).abs() < 1e-9, "{r} {z}");
        assert_eq!(b.face_list().len(), faces - 1);
        let sharp = edge::tolerance(&b, removal.sharp_edge().unwrap()).unwrap();
        assert!(sharp <= tol, "{sharp} {tol}");
        let after = widest_edge_tolerance(&b);
        assert!(after <= tol, "{after} {tol}");
    }

    fn widest_edge_tolerance(b: &Brep) -> f64 {
        b.edge_list()
            .iter()
            .map(|&e| edge::tolerance(b, e).unwrap())
            .fold(0.0, max2)
    }

    fn z_axis() -> Axis {
        Axis {
            origin: Point3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
        }
    }

    #[test]
    fn profile_lines_of_the_coaxial_surfaces() {
        let k = Kernel::default();
        let axis = z_axis();
        let plane = Surface::from(Plane::from_normal(
            Point3::new(0.0, 0.0, 2.0),
            Vec3::new(0.0, 0.0, 1.0),
        ));
        assert_eq!(
            profile_line(&plane, &axis, 1e-6),
            Some(([0.0, 2.0], [1.0, 0.0]))
        );
        let cylinder = Surface::from(
            Cone::new_cylinder_unbounded(&k, Point3::ZERO, Vec3::X, Vec3::Y, 5.0, false, true)
                .unwrap(),
        );
        assert_eq!(
            profile_line(&cylinder, &axis, 1e-6),
            Some(([5.0, 0.0], [0.0, 1.0]))
        );
        let cone = Surface::from(
            Cone::new_unbounded(&k, Point3::ZERO, Vec3::X, Vec3::Y, 5.0, 45.0, false, true)
                .unwrap(),
        );
        let (p, d) = profile_line(&cone, &axis, 1e-6).unwrap();
        assert_eq!(p, [5.0, 0.0]);
        let h = 0.5_f64.sqrt();
        assert!(
            (d[0] - h).abs() < 1e-12 && (d[1] - h).abs() < 1e-12,
            "{d:?}"
        );
        let tilted = Surface::from(Plane::from_normal(Point3::ZERO, Vec3::new(1.0, 0.0, 0.0)));
        assert_eq!(profile_line(&tilted, &axis, 1e-6), None);
        let offset = Surface::from(
            Cone::new_cylinder_unbounded(
                &k,
                Point3::new(3.0, 0.0, 0.0),
                Vec3::X,
                Vec3::Y,
                5.0,
                false,
                true,
            )
            .unwrap(),
        );
        assert_eq!(profile_line(&offset, &axis, 1e-6), None);
    }

    #[test]
    fn cylinder_section_bounds_enclose_the_height_of_a_tilted_plane() {
        const OFFSET: f64 = 1_099_511_627_776.0; // 2^40
        let k = Kernel::default();
        let origin = Point3::new(OFFSET, -OFFSET, OFFSET);
        let radius = 1e6;
        let cylinder =
            Cone::new_cylinder_unbounded(&k, origin, Vec3::X, Vec3::Y, radius, false, true)
                .unwrap();
        let slope = 1e-10;
        let plane = Plane::from_normal(origin + Vec3::Z * 4.0, Vec3::new(slope, 0.0, 1.0));
        let (height, _) = cylinder_section_bounds(&cylinder, &plane, 1e-7).unwrap();
        assert!(height.min() <= 4.0 - radius * slope);
        assert!(height.max() >= 4.0 + radius * slope);
    }

    /// A hole chamfer's plane `z = 0` and cylinder `r = 5` meet at `(5, 0)`.
    #[test]
    fn a_hole_chamfers_apex_is_closed_form() {
        let plane = ([0.0, 0.0], [1.0, 0.0]);
        let cylinder = ([5.0, 0.0], [0.0, 1.0]);
        assert_eq!(profile_apex(plane, cylinder), Some([5.0, 0.0]));
        assert_eq!(profile_apex(cylinder, plane), Some([5.0, 0.0]));
        assert_eq!(profile_apex(plane, ([0.0, 3.0], [1.0, 0.0])), None);
    }

    #[test]
    fn a_cone_against_the_axis_has_the_reversed_profile() {
        let k = Kernel::default();
        let down = Vec3::new(0.0, -1.0, 0.0);
        let cone = Surface::from(
            Cone::new_unbounded(&k, Point3::ZERO, Vec3::X, down, 5.0, 45.0, false, true).unwrap(),
        );
        let (p, d) = profile_line(&cone, &z_axis(), 1e-6).unwrap();
        let h = 0.5_f64.sqrt();
        assert_eq!(p, [5.0, 0.0]);
        assert!(
            (d[0] + h).abs() < 1e-12 && (d[1] - h).abs() < 1e-12,
            "{d:?}"
        );
    }

    /// A plane one degree off the axis is refused up front, not given an apex that drifts.
    #[test]
    fn a_plane_a_degree_off_the_axis_has_no_profile_line() {
        let a = 1.0_f64.to_radians();
        let tilted = Surface::from(Plane::from_normal(
            Point3::ZERO,
            Vec3::new(det::sin(a), 0.0, det::cos(a)),
        ));
        assert_eq!(profile_line(&tilted, &z_axis(), 1e-6), None);
    }

    /// A band's far edge lies on the apex circle only when its curve data proves it: an exact
    /// circle about the axis at the apex does; a spline through the apex circle at each of nine
    /// evenly spaced samples, dipping into the band between them, does not, and the band is left
    /// out; a ruling from the rail to the apex lies on the band, short of the apex.
    #[test]
    fn a_far_edge_on_the_apex_only_at_its_samples_leaves_the_band_out() {
        use crate::curve::ellipse::Ellipse;
        use crate::curve::line::Line;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_fit::p1::ParamMethod;

        let k = Kernel::default();
        let axis = z_axis();
        let (rail, apex, tol) = ([3.0, 9.0], [3.0, 10.0], 1e-6);
        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let circle: Curve = Ellipse::create_canonical_circle(&k, &frame, 3.0, None, None)
            .unwrap()
            .into();
        let ivl = circle.natural_interval();
        assert_eq!(
            edge_toward_apex(&k, &circle, &ivl, rail, &axis, apex, tol).unwrap(),
            Some(true)
        );

        // Seventeen points at evenly spaced parameters round half the apex circle: the even ones
        // on it, the odd ones half-way down towards the rail.
        let points: Vec<Point3> = (0..=16)
            .map(|j| {
                let a = PI * f64::from(j) / 16.0;
                let z = if j % 2 == 0 { 10.0 } else { 9.5 };
                Point3::new(3.0 * det::cos(a), 3.0 * det::sin(a), z)
            })
            .collect();
        let spline = Curve::from(
            BSplineCurve::create_interpolating_curve(
                ParamMethod::Uniform,
                3,
                3,
                &points,
                &[],
                None,
                false,
            )
            .unwrap(),
        );
        let ivl = spline.natural_interval();
        let at = |f: f64| profile_point(&axis, spline.evaluate_point(&k, ivl.evaluate(f)).unwrap());
        for i in 0..=NUM_SAMPLES {
            let [r, z] = at(f64::from(i) / f64::from(NUM_SAMPLES));
            assert!(
                (r - 3.0).abs() < tol && (z - 10.0).abs() < tol,
                "sample {i}: {r}, {z}"
            );
        }
        let [_, z] = at(1.0 / 16.0);
        assert!((z - 9.5).abs() < tol, "{z}");
        assert_eq!(
            edge_toward_apex(&k, &spline, &ivl, rail, &axis, apex, tol).unwrap(),
            None
        );

        let ruling = Curve::from(Line::from_points(
            Point3::new(0.0, 3.0, 9.0),
            Point3::new(0.0, 3.0, 10.0),
            3,
        ));
        let ivl = ruling.natural_interval();
        assert_eq!(
            edge_toward_apex(&k, &ruling, &ivl, rail, &axis, apex, tol).unwrap(),
            Some(false)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
