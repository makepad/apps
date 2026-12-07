
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::float_cmp
    )]

    use super::{
        placement, seams_back, seams_clear_of_loops, turn_on_copy, Clearance, Leave, Placement,
    };
    use crate::boolean::api_brep::boolean_difference;
    use crate::kernel::Kernel;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_primitives::create_cylinder;
    use crate::surface::surface::{Surface, SurfaceKind};
    use crate::topology::brep::p1 as bp1;
    use crate::topology::proto_topology::p1::api_transform::{api_rotate, TransformObject};
    use crate::topology::{Brep, FaceId};

    /// A Ø100 × 120 drum about Z with a Ø6 radial hole from 30 off the axis out through its
    /// side at Z = 20, the hole's axis `at` degrees round from +X.
    fn drum_with_a_hole(k: &mut Kernel, at: f64) -> Brep {
        let drum = create_cylinder(k, Point3::new(0.0, 0.0, 0.0), 50.0, 120.0).unwrap();
        let mut drill = create_cylinder(k, Point3::new(30.0, 0.0, 20.0), 3.0, 25.0).unwrap();
        let (y, z) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let drilled = Some(TransformObject::Brep(&mut drill));
        api_rotate(k, drilled, Point3::new(30.0, 0.0, 20.0), y, 90.0).unwrap();
        let drilled = Some(TransformObject::Brep(&mut drill));
        api_rotate(k, drilled, Point3::new(0.0, 0.0, 0.0), z, at).unwrap();
        let mut part = boolean_difference(k, drum, drill).unwrap();
        part.refresh_cached_topology();
        part
    }

    /// The faces of `b` with what [`placement`] makes of each: `None` for a turn.
    fn placements(k: &Kernel, b: &mut Brep) -> Vec<(FaceId, Option<Leave>)> {
        let mut out = Vec::new();
        for f in bp1::faces(b, None).unwrap() {
            let why = match placement(k, b, f).unwrap() {
                Placement::Turn(_) => None,
                Placement::Leave(why) => Some(why),
            };
            out.push((f, why));
        }
        out
    }

    /// Whether face `f` of `b` is on a cylinder of radius `r`.
    fn on_cylinder(b: &Brep, f: FaceId, r: f64) -> bool {
        matches!(
            b.face(f).unwrap().surface.as_ref().map(Surface::kind),
            Some(SurfaceKind::Cone(c)) if c.is_cylinder() && (c.radius(0.0) - r).abs() < 1e-9
        )
    }

    /// Only the drum's side, a band with a hole, is turned. The caps and the hole's floor are
    /// not cones, the hole's wall and a plain drum's side are bands with no hole: each is
    /// left, for its own reason, and none of that is a failure.
    #[test]
    fn a_band_with_a_hole_is_turned_and_every_other_face_left_for_its_reason() {
        let mut k = Kernel::default();
        let mut b = drum_with_a_hole(&mut k, 40.0);
        let got = placements(&k, &mut b);
        assert_eq!(got.len(), 5, "{got:?}");
        for &(f, why) in &got {
            let want = if on_cylinder(&b, f, 50.0) {
                None
            } else if on_cylinder(&b, f, 3.0) {
                Some(Leave::NoHole)
            } else {
                Some(Leave::NotAClosedCone)
            };
            assert_eq!(why, want, "face {f:?}: {got:?}");
        }
        let mut plain = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 50.0, 120.0).unwrap();
        let got = placements(&k, &mut plain);
        let sides: Vec<_> = got
            .iter()
            .filter(|(_, why)| *why == Some(Leave::NoHole))
            .collect();
        assert_eq!(sides.len(), 1, "{got:?}");
        // the drum's side turned: its seam is then in the middle of the gap, and left
        let cleared = seams_clear_of_loops(&mut k, &mut b, &[], Clearance::Holes).unwrap();
        assert_eq!(cleared.turned.len(), 1);
        assert!(cleared.not_cleared.is_empty(), "{:?}", cleared.not_cleared);
        let side = got_side(&b);
        assert!(matches!(
            placement(&k, &mut b, side).unwrap(),
            Placement::Leave(Leave::AlreadyClear)
        ));
    }

    /// The drum's side face of `b`.
    fn got_side(b: &Brep) -> FaceId {
        bp1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| on_cylinder(b, f, 50.0))
            .unwrap()
    }

    /// Whether face `f` of `b` is on the cone `c`, placed as it is.
    fn on_cone(b: &Brep, f: FaceId, c: &Surface) -> bool {
        let SurfaceKind::Cone(c) = c.kind() else {
            return false;
        };
        matches!(
            b.face(f).unwrap().surface.as_ref().map(Surface::kind),
            Some(SurfaceKind::Cone(now)) if now.approx_eq(c)
        )
    }

    /// A turn that fails is a failure, not a face left: its typed cause comes back and the
    /// body is as it was (a turn of a face the body does not have). A turn that builds
    /// replaces the body, and the turn back reports no face kept on the turned seam.
    #[test]
    fn a_failed_turn_keeps_its_cause_and_leaves_the_body_as_it_was() {
        let mut k = Kernel::default();
        let mut b = drum_with_a_hole(&mut k, 40.0);
        let side = got_side(&b);
        let input = b.face(side).unwrap().surface.clone().unwrap();
        let faces = bp1::faces(&b, None).unwrap().len();
        let cause = turn_on_copy(&mut k, &mut b, FaceId::from_index(999), input.clone())
            .unwrap()
            .expect("the turn of a face the body lacks fails");
        assert!(!cause.is_unported_or_cancelled(), "{cause}");
        assert_eq!(bp1::faces(&b, None).unwrap().len(), faces);
        assert!(on_cone(&b, side, &input));
        // turned clear of the hole and back
        let cleared = seams_clear_of_loops(&mut k, &mut b, &[], Clearance::Holes).unwrap();
        assert!(!on_cone(&b, side, &input));
        let not_restored = seams_back(&mut k, &mut b, &cleared.turned).unwrap();
        assert!(not_restored.is_empty(), "{not_restored:?}");
        assert!(on_cone(&b, side, &input));
    }

    /// SolidCraft #14376: a 270° corner cylinder lobe at `(-15, +15)` has no seam edge, yet its
    /// concave box-wall boundary sits right on `u = 0°/360°`. `Clearance::Holes` leaves it alone,
    /// while `Clearance::Features` turns its seam into the middle of the unused 90° quadrant
    /// (315°), after which it reports `AlreadyClear` and `seams_back` restores the original chart.
    #[test]
    fn an_open_arc_corner_cylinder_turns_its_seam_into_the_unused_gap() {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let box_body =
            create_box(&mut k, Point3::new(-15.0, -15.0, 0.0), 30.0, 30.0, 12.0).unwrap();
        let lobe = create_cylinder(&mut k, Point3::new(-15.0, 15.0, 0.0), 5.0, 6.0).unwrap();
        let mut part = boolean_union(&mut k, box_body, lobe).unwrap();
        part.refresh_cached_topology();

        let cyl_face = bp1::faces(&part, None)
            .unwrap()
            .into_iter()
            .find(|&f| on_cylinder(&part, f, 5.0))
            .unwrap();
        let input = part.face(cyl_face).unwrap().surface.clone().unwrap();

        // Holes-only clearance leaves a seam-less open-arc face untouched.
        let holes = seams_clear_of_loops(&mut k, &mut part, &[], Clearance::Holes).unwrap();
        assert!(holes.turned.is_empty());
        assert!(on_cone(&part, cyl_face, &input));

        // Feature clearance turns its seam into the unused 90° quadrant (around 315°).
        let cleared = seams_clear_of_loops(&mut k, &mut part, &[], Clearance::Features).unwrap();
        assert_eq!(cleared.turned.len(), 1);
        assert!(cleared.not_cleared.is_empty(), "{:?}", cleared.not_cleared);
        assert!(!on_cone(&part, cyl_face, &input));
        let Some(SurfaceKind::Cone(turned)) = part
            .face(cyl_face)
            .unwrap()
            .surface
            .as_ref()
            .map(Surface::kind)
        else {
            panic!("expected cone after turn");
        };
        let x = turned.rev().position().x_axis();
        let angle = crate::math::det::atan2(x.y, x.x).rem_euclid(2.0 * crate::math::PI);
        let want = 1.75 * crate::math::PI; // 315°
        assert!(
            (angle - want).abs() < 1e-3,
            "turned seam angle {angle} vs expected {want}"
        );
        assert!(matches!(
            placement(&k, &mut part, cyl_face).unwrap(),
            Placement::Leave(Leave::AlreadyClear)
        ));

        let not_restored = seams_back(&mut k, &mut part, &cleared.turned).unwrap();
        assert!(not_restored.is_empty(), "{not_restored:?}");
        assert!(on_cone(&part, cyl_face, &input));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
