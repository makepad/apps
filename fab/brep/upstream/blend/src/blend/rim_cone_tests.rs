
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_cylinder};

    /// A plan on the crest of radius 5 about the z axis through the origin, of distance `d`.
    fn cone(d: f64, bore: bool) -> RimCone {
        RimCone {
            centre: Point3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radial: Vec3::new(1.0, 0.0, 0.0),
            radius: 5.0,
            distance: d,
            depth: d,
            bore,
            section: section(5.0, d, bore),
            tolerance: 1e-9,
            zone: 1e-9,
        }
    }

    /// The section's corners, for d = 2 on r = 5 (margin 0.25): a bore's reach out to the foot
    /// on the face, 7, and in past the crest, 4.75; a boss's in to 3 and out past it, 5.25.
    /// The first two lie on the line through both feet at 45° (ρ - h = r + d for a bore, ρ + h
    /// = r - d for a boss).
    #[test]
    fn the_section_is_the_chamfers_triangle_and_its_margins() {
        assert_eq!(
            section(5.0, 2.0, true),
            [[4.75, -2.25], [7.25, 0.25], [4.75, 0.25]]
        );
        assert_eq!(
            section(5.0, 2.0, false),
            [[5.25, -2.25], [2.75, 0.25], [5.25, 0.25]]
        );
        for [rho, h] in &section(5.0, 2.0, true)[..2] {
            assert_eq!(rho - h, 7.0);
        }
        for [rho, h] in &section(5.0, 2.0, false)[..2] {
            assert_eq!(rho + h, 3.0);
        }
    }

    /// A chamfer 2 along the face and 4 down the wall (a thread's end at 26.57° to the axis):
    /// the margins are an eighth of each, 0.25 out and 0.5 up, and the first two corners lie on
    /// the cone through the feet (7, 0) and (5, -4) of a bore, (3, 0) and (5, -4) of a boss:
    /// h = 2 (ρ - 7) and h = 2 (3 - ρ). Its ring is π 2 4 (5 ± 2/3).
    #[test]
    fn an_unequal_section_runs_on_the_cone_through_both_feet() {
        assert_eq!(
            section_of(5.0, 2.0, 4.0, true),
            [[4.75, -4.5], [7.25, 0.5], [4.75, 0.5]]
        );
        assert_eq!(
            section_of(5.0, 2.0, 4.0, false),
            [[5.25, -4.5], [2.75, 0.5], [5.25, 0.5]]
        );
        for [rho, h] in &section_of(5.0, 2.0, 4.0, true)[..2] {
            assert_eq!(*h, 2.0 * (rho - 7.0));
        }
        for [rho, h] in &section_of(5.0, 2.0, 4.0, false)[..2] {
            assert_eq!(*h, 2.0 * (3.0 - rho));
        }
        let mut c = cone(2.0, true);
        c.depth = 4.0;
        let pi = std::f64::consts::PI;
        assert!((c.ring_volume() - pi * 8.0 * (5.0 + 2.0 / 3.0)).abs() < 1e-12);
    }

    /// The ring off a bore of r = 5 at d = 3: π 9 (5 + 1) = 54π; off a boss: π 9 (5 - 1) = 36π.
    /// Some material and up to the ring (and its accuracy) is the ring's; none, or a millionth
    /// more than the slack allows, is not.
    #[test]
    fn the_ring_is_the_triangle_turned_at_its_centroid() {
        let pi = std::f64::consts::PI;
        assert_eq!(cone(3.0, true).ring_volume(), 54.0 * pi);
        assert_eq!(cone(3.0, false).ring_volume(), 36.0 * pi);
        let c = cone(3.0, true);
        let ring = c.ring_volume();
        assert!(c.takes_only_the_ring(ring));
        assert!(c.takes_only_the_ring(ring * 0.5));
        assert!(!c.takes_only_the_ring(0.0));
        assert!(!c.takes_only_the_ring(-1.0));
        assert!(!c.takes_only_the_ring(ring * (1.0 + 2.0 * RING_SLACK)));
        assert!(!c.takes_only_the_ring(f64::NAN));
    }

    /// A plain hole's rim and a plain shaft's are each one whole circle: no thread crosses
    /// them, so they get no plan at any size, and no size that is not a positive number gets
    /// one either.
    /// A thread's end on a d10 shaft 20 long: the end's cone where the numbers make a section,
    /// none where the centre or the axis is not finite (or the axis has no length).
    #[test]
    fn a_threads_end_needs_a_finite_centre_and_axis() -> Result<()> {
        let mut k = Kernel::default();
        let mut shaft = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 20.0)?;
        let up = Vec3::new(0.0, 0.0, 1.0);
        let top = Point3::new(0.0, 0.0, 20.0);
        let end = |k: &Kernel, b: &mut Brep, c: Point3, a: Vec3| {
            RimCone::at_end(k, b, c, a, 5.0, 1.0, 1.0, false, f64::INFINITY)
        };
        let cone = end(&k, &mut shaft, top, up)?.expect("the end's cone");
        assert_eq!(cone.section, section(5.0, 1.0, false));
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(end(&k, &mut shaft, Point3::new(x, 0.0, 20.0), up)?, None);
            assert_eq!(end(&k, &mut shaft, top, Vec3::new(0.0, x, 1.0))?, None);
        }
        assert_eq!(end(&k, &mut shaft, top, Vec3::new(0.0, 0.0, 0.0))?, None);
        Ok(())
    }

    #[test]
    fn a_plain_rim_gets_no_plan() -> Result<()> {
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(-15.0, -15.0, 0.0), 30.0, 30.0, 30.0)?;
        let drill = create_cylinder(&mut k, Point3::new(0.0, 0.0, -1.0), 5.0, 32.0)?;
        let mut holed = crate::boolean::api_brep::boolean(
            &mut k,
            block,
            drill,
            crate::geom::a_object::BooleanOperation::Difference,
        )?
        .result;
        let mut shaft = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 20.0)?;
        for (b, z) in [(&mut holed, 30.0), (&mut shaft, 20.0)] {
            let mut rims = Vec::new();
            for e in b.edges().ids().collect::<Vec<_>>() {
                let Some(curve) = edge::evaluation_curve(b, e)? else {
                    continue;
                };
                if let Some((c, _, r)) = circle_of(&curve) {
                    if (c.z - z).abs() < 1e-9 && (r - 5.0).abs() < 1e-9 {
                        rims.push(e);
                    }
                }
            }
            assert_eq!(rims.len(), 1, "the top rim at z = {z}");
            assert!(!crosses_a_screw_wall(b, &rims)?, "z = {z}");
            assert!(!crosses_a_screw_wall(b, &[])?);
            for d in [0.5, 1.0, 2.0, 0.0, -1.0, f64::NAN, f64::INFINITY] {
                assert_eq!(plan(&k, b, &rims, d)?, None, "z = {z}, d = {d}");
            }
            assert_eq!(plan(&k, b, &[], 1.0)?, None);
        }
        Ok(())
    }

    /// A plain hole drilled in two halves (two half cylinders cut one after the other) has a
    /// wall of two cylinder faces and a rim of two arcs of one radius on them, and no thread:
    /// it gets no plan, whichever arc is picked, alone or with the other.
    #[test]
    fn a_plain_rim_of_two_arcs_on_two_cylinder_faces_gets_no_plan() -> Result<()> {
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(-15.0, -15.0, 0.0), 30.0, 30.0, 30.0)?;
        let mut holed = block;
        for (from, to) in [(0.0, 180.0), (180.0, 360.0)] {
            let half = crate::primitive::api_primitives::create_partial_cylinder(
                &mut k,
                Point3::new(0.0, 0.0, -1.0),
                5.0,
                32.0,
                from,
                to,
            )?;
            holed = crate::boolean::api_brep::boolean(
                &mut k,
                holed,
                half,
                crate::geom::a_object::BooleanOperation::Difference,
            )?
            .result;
        }
        let mut arcs = Vec::new();
        for e in holed.edges().ids().collect::<Vec<_>>() {
            let Some(curve) = edge::evaluation_curve(&holed, e)? else {
                continue;
            };
            if let Some((c, _, r)) = circle_of(&curve) {
                if (c.z - 30.0).abs() < 1e-9 && (r - 5.0).abs() < 1e-9 {
                    arcs.push(e);
                }
            }
        }
        assert_eq!(arcs.len(), 2, "the top rim's two arcs");
        let mut walls = Vec::new();
        for &e in &arcs {
            for f in faces_of(&holed, e)? {
                if matches!(support_of(&holed, f)?, Some(Support::Cylinder(..))) {
                    walls.push(f);
                }
            }
        }
        walls.dedup();
        assert_eq!(walls.len(), 2, "the wall's two faces");
        for picked in [&arcs[..1], &arcs[1..], &arcs[..]] {
            assert!(!crosses_a_screw_wall(&holed, picked)?);
            for d in [0.5, 1.0, 2.0] {
                assert_eq!(plan(&k, &mut holed, picked, d)?, None, "d = {d}");
            }
        }
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
