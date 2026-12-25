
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

    /// #36539: a drum r 5 about Z, its seam at +X, cut off by the plane z = 20 - x / 2, which
    /// leans along X: its side is shortest at +X and longest at -X. The side has no hole and no
    /// feature, so the seam stayed at +X. It is moved to -X, where the band is longest, and is
    /// put back after. A drum with parallel rims is left.
    #[test]
    fn a_slanted_rims_band_has_its_seam_put_on_its_longest_ruling() {
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let drum = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 30.0).unwrap();
        let mut plain = drum.clone_standing_for_self().unwrap();
        let mut cutter =
            create_box(&mut k, Point3::new(-50.0, -50.0, 20.0), 100.0, 100.0, 50.0).unwrap();
        let lean = crate::math::det::atan2(0.5, 1.0).to_degrees();
        let turned = Some(TransformObject::Brep(&mut cutter));
        let y = Vec3::new(0.0, 1.0, 0.0);
        api_rotate(&mut k, turned, Point3::new(0.0, 0.0, 20.0), y, lean).unwrap();
        let mut part = boolean_difference(&mut k, drum, cutter).unwrap();
        part.refresh_cached_topology();
        let side = bp1::faces(&part, None)
            .unwrap()
            .into_iter()
            .find(|&f| on_cylinder(&part, f, 5.0))
            .unwrap();
        let input = part.face(side).unwrap().surface.clone().unwrap();

        let features = seams_clear_of_loops(&mut k, &mut part, &[], Clearance::Features).unwrap();
        assert!(features.turned.is_empty());
        let slanted = Clearance::SlantedRims;
        let cleared = seams_clear_of_loops(&mut k, &mut part, &[], slanted).unwrap();
        assert!(cleared.not_cleared.is_empty(), "{:?}", cleared.not_cleared);
        assert_eq!((cleared.features, cleared.turned.len()), (1, 1));
        let Some(SurfaceKind::Cone(turned)) =
            part.face(side).unwrap().surface.as_ref().map(Surface::kind)
        else {
            panic!("a cylinder still");
        };
        let x = turned.rev().position().x_axis();
        assert!(x.x < -1.0 + 1e-9, "the seam is at -X: {x:?}");

        let not_restored = seams_back(&mut k, &mut part, &cleared.turned).unwrap();
        assert!(not_restored.is_empty(), "{not_restored:?}");
        assert!(on_cone(&part, side, &input));

        let left = seams_clear_of_loops(&mut k, &mut plain, &[], slanted).unwrap();
        assert_eq!((left.features, left.turned.len()), (0, 0));
    }

    /// A block with a ball's half standing on its side (solidcraft#31454): the ball's poles are
    /// vertices of the rim, and its sphere is placed about the side's normal, the poles then
    /// clear of the rim, where a second pass leaves it. So is the sphere of the same ball a
    /// millimetre into the side; on the top its axis is that face's normal already. On the side x = 30 the
    /// ball's seam runs down the middle of the half and splits it in two faces, each with both
    /// poles on its rim: each is placed about its own middle, 45 degrees off the side's normal.
    #[test]
    fn a_sphere_with_its_poles_on_its_faces_rim_is_placed_about_the_rims_normal() {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::{create_box, create_sphere};

        let (y, z) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let middle = Vec3::new(
            crate::math::det::sqrt(0.5),
            crate::math::det::sqrt(0.5),
            0.0,
        );
        for (centre, placed, along) in [
            (Point3::new(5.0, -20.0, 15.0), 1, y),
            (Point3::new(5.0, 20.0, 15.0), 1, y),
            (Point3::new(30.0, 0.0, 15.0), 2, middle),
            (Point3::new(-30.0, 0.0, 15.0), 1, Vec3::new(1.0, 0.0, 0.0)),
            (Point3::new(5.0, -19.0, 15.0), 1, y),
            (Point3::new(5.0, 0.0, 30.0), 0, z),
        ] {
            let mut k = Kernel::default();
            let corner = Point3::new(-30.0, -20.0, 0.0);
            let block = create_box(&mut k, corner, 60.0, 40.0, 30.0).unwrap();
            let ball = create_sphere(&mut k, centre, 5.0).unwrap();
            let mut part = boolean_union(&mut k, block, ball).unwrap();
            part.refresh_cached_topology();
            let axis = |b: &Brep| {
                let faces = bp1::faces(b, None).unwrap().into_iter();
                let mut axes = faces.filter_map(|f| match b.face(f).unwrap().surface.as_ref() {
                    Some(s) => match s.kind() {
                        SurfaceKind::Sphere(s) => Some(s.base().position().z_axis()),
                        _ => None,
                    },
                    None => None,
                });
                axes.next().unwrap()
            };
            let poles = Clearance::SpherePoles;
            let cleared = seams_clear_of_loops(&mut k, &mut part, &[], poles).unwrap();
            assert!(cleared.not_cleared.is_empty(), "{:?}", cleared.not_cleared);
            assert_eq!(cleared.features, placed, "{centre:?}");
            // the two halves' middles are either side of the side's normal
            let axis = axis(&part);
            let axis = Vec3::new(axis.x.abs(), axis.y.abs(), axis.z.abs());
            let off = axis.cross(along).length();
            assert!(off < 1e-12, "{centre:?}: {off}");
            let again = seams_clear_of_loops(&mut k, &mut part, &[], poles).unwrap();
            assert_eq!(again.features, 0, "{centre:?}");
        }
    }

    /// tangency-labs/solidcraft#31454: a ball of radius 5 with its centre on the side face y =
    /// -20 of a block, cut from it, leaves a half-ball dimple whose face is bounded by two
    /// meridians from pole to pole, one of them on the sphere's seam (u = 0°, along +X). The
    /// meridians' control points at the poles lie on the axis and were not enclosed, so the
    /// face was left (`LoopNotEnclosed`), and the shell refused the dimple's offset where it met
    /// the seam (`LoopGapUncertified`). A pole holds no angle: the face covers u in [0°, 180°]
    /// and its seam is turned into the middle of it, 90°, then back.
    #[test]
    fn a_half_ball_dimple_on_a_side_turns_its_seam_onto_the_face() {
        use crate::primitive::api_primitives::{create_box, create_sphere};

        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(-30.0, -20.0, 0.0), 60.0, 40.0, 30.0).unwrap();
        let ball = create_sphere(&mut k, Point3::new(5.0, -20.0, 15.0), 5.0).unwrap();
        let mut part = boolean_difference(&mut k, block, ball).unwrap();
        part.refresh_cached_topology();
        let sphere_face = bp1::faces(&part, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    part.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Sphere(_))
                )
            })
            .unwrap();
        let angle = |part: &Brep| {
            let Some(SurfaceKind::Sphere(s)) = part
                .face(sphere_face)
                .unwrap()
                .surface
                .as_ref()
                .map(Surface::kind)
            else {
                panic!("a sphere");
            };
            let x = s.base.position().x_axis();
            crate::math::det::atan2(x.y, x.x).rem_euclid(2.0 * crate::math::PI)
        };
        assert!(angle(&part).abs() < 1e-9, "the seam starts along +X");

        let cleared = seams_clear_of_loops(&mut k, &mut part, &[], Clearance::Features).unwrap();
        assert_eq!(cleared.turned.len(), 1);
        assert!(cleared.not_cleared.is_empty(), "{:?}", cleared.not_cleared);
        let want = 0.5 * crate::math::PI; // 90°
        assert!(
            (angle(&part) - want).abs() < 1e-3,
            "turned seam angle {} vs {want}",
            angle(&part)
        );

        let not_restored = seams_back(&mut k, &mut part, &cleared.turned).unwrap();
        assert!(not_restored.is_empty(), "{not_restored:?}");
        assert!(
            angle(&part).abs() < 1e-9,
            "the seam is back along +X: {}",
            angle(&part)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
