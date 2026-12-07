
    use super::*;
    use crate::surface::cone::Cone;
    use crate::surface::plane::Plane;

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

    /// A ring chamfer whose sharp edge cannot be built gets the ring removal's own refusal,
    /// not the four-sided removal's (of a three-edged face); the B-rep is left as it was.
    #[test]
    fn a_ring_chamfer_whose_sharp_edge_is_refused_gets_the_ring_removals_refusal() {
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
        let before = (trimmed_uses(&b), b.face_list().len(), b.edge_list().len());
        let refusal =
            crate::blend::fillet_removal::delete_fillet_face(&mut k, &mut b, chamfer, None)
                .unwrap_err();
        assert_eq!(
            refusal.blend_failure(),
            Some(&BlendFailure::RemovalRefused(R::TangentSurfacesDoNotMeet))
        );
        assert!(refusal.is_refusal() && !refusal.is_defect());
        let after = (trimmed_uses(&b), b.face_list().len(), b.edge_list().len());
        assert_eq!(before, after);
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
