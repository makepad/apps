
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_sphere};
    use crate::query::api_queries::face_bounding_box;
    use crate::query::exact::{distance2, le, Exact, Samples};

    /// When `lower` equals the computed length, or is adjacent to its inflated value,
    /// `gap + lower >= |z-a|` exactly, including positive gaps lost by cancellation.
    #[test]
    fn the_gap_covers_the_exact_step_at_float_neighbours() {
        for (a, z) in Samples::steps() {
            let step = (z - a).length();
            let inflated = step * (1.0 + gamma(4));
            // Both sides of the critical product, plus the equal-length case and
            // the clamp-to-zero case: four lower bounds for each of 4096 steps.
            for lower in [step, inflated.next_down(), inflated, inflated.next_up()] {
                let gap = gap_of(step, lower);
                assert!(gap >= 0.0);
                le(
                    &distance2(a, z),
                    &Exact::of(gap).add(&Exact::of(lower)).square(),
                );
            }
        }
    }

    /// After the length product has rounded, the final charge must cover the exact
    /// subtraction `inflated - lower`; non-nearby operands exercise inexact subtraction.
    #[test]
    fn the_final_gap_subtraction_is_rounded_up_exactly() {
        let mut rng = Samples::new();
        // 4096 independent mantissas; 1/8 keeps subtraction away from Sterbenz's
        // exact-subtraction interval, unlike the near-equal lower bounds above.
        for _ in 0..4096 {
            let step = rng.mantissa();
            let lower = rng.mantissa() * 0.125;
            let inflated = step * (1.0 + gamma(4));
            le(
                &Exact::of(inflated).sub(&Exact::of(lower)),
                &Exact::of(gap_of(step, lower)),
            );
        }
    }

    /// The 20 mm block's top face (`z = 20`).
    fn top(k: &Kernel, b: &Brep) -> FaceId {
        brep_p1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let bx = face_bounding_box(k, b, f, true).unwrap();
                (bx.min().z - 20.0).abs() < 1e-9 && (bx.max().z - 20.0).abs() < 1e-9
            })
            .unwrap()
    }

    fn room(r: WallRoom) -> (Point3, f64) {
        match r {
            WallRoom::Room {
                centre,
                clearance,
                gap,
            } => {
                // the path's unproved part is the first ball's rounding at its sample
                assert!((0.0..=1e-9).contains(&gap), "{gap}");
                (centre, clearance)
            }
            other => panic!("no room shown: {other:?}"),
        }
    }

    /// A 20 mm block open at the top: a wall leaves room while it and its margin are within
    /// the half width, 10; the witness is proved that far from the four sides and the bottom.
    #[test]
    fn an_open_block_has_room_up_to_its_half_width() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let open = [top(&k, &b)];
        let wall = 9.9;
        let (c, clearance) = room(shell_wall_room(&mut k, &mut b, &open, wall).unwrap());
        assert!(clearance > wall, "{clearance}");
        // the clearance is a lower bound of the closed form: the nearest of the five walls
        let exact = [c.x, 20.0 - c.x, c.y, 20.0 - c.y, c.z]
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        assert!(clearance <= exact + 1e-12, "{clearance} {exact}");
        assert_eq!(
            shell_wall_room(&mut k, &mut b, &open, 10.5).unwrap(),
            WallRoom::NotShown
        );
    }

    #[test]
    fn a_ball_has_room_inside_its_radius() {
        let mut k = Kernel::default();
        let mut b = create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let (c, clearance) = room(shell_wall_room(&mut k, &mut b, &[], 9.0).unwrap());
        assert!(
            clearance > 9.0 && clearance <= 10.0 - c.length() + 1e-12,
            "{clearance}"
        );
        assert_eq!(
            shell_wall_room(&mut k, &mut b, &[], 10.5).unwrap(),
            WallRoom::NotShown
        );
    }

    #[test]
    fn every_face_open_has_no_walls() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let all = brep_p1::faces(&b, None).unwrap();
        assert_eq!(
            shell_wall_room(&mut k, &mut b, &all, 50.0).unwrap(),
            WallRoom::NoWalls
        );
    }

    /// A wall that is not finite and positive, and a body that is no closed solid, are refused
    /// before any search: a wall of -1 in the 20 mm block found a "room" outside it before.
    #[test]
    fn a_wall_or_body_out_of_its_domain_is_refused() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let open = [top(&k, &b)];
        for wall in [-1.0, 0.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(
                    shell_wall_room(&mut k, &mut b, &open, wall),
                    Err(SolidError::InvalidInput { .. })
                ),
                "{wall}"
            );
        }
        let mut sheet =
            crate::primitive::api_primitives::create_plane(&mut k, Point3::ZERO, 10.0, 10.0)
                .unwrap();
        assert!(matches!(
            shell_wall_room(&mut k, &mut sheet, &[], 1.0),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// A face on an offset surface (no NURBS form to bound): refused naming it, before the
    /// search.
    #[test]
    fn a_face_the_bound_cannot_measure_is_named() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let f = top(&k, &b);
        let base = b.face(f).unwrap().surface.clone().unwrap();
        let off =
            crate::surface::offset_surface::OffsetSurface::new(&k, 0.0, base, true, 0).unwrap();
        b.face_mut(f).unwrap().surface = Some(crate::surface::surface::Surface::from(off));
        assert_eq!(
            shell_wall_room(&mut k, &mut b, &[], 5.0).unwrap(),
            WallRoom::Unmeasurable { face: f }
        );
    }

    /// A witness whose path leaves a ball (its step longer than the ball is proved free) does
    /// not certify; nor one whose last centre is within the wall.
    #[test]
    fn a_witness_that_does_not_certify_is_passed_over() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let all = brep_p1::faces(&b, None).unwrap();
        let s = Point3::new(10.0, 10.0, 0.0);
        let c0 = Point3::new(10.0, 10.0, 1.0);
        // a step of 15 from a ball 1 from the bottom
        let far = Point3::new(10.0, 10.0, 16.0);
        assert_eq!(
            certified(&k, &b, &all, &all, s, &[c0, far], 2.0, 2.1).unwrap(),
            None
        );
        // in the middle, 10 from every face, but asked for a wall of 10
        let mid = Point3::new(10.0, 10.0, 10.0);
        // a ball 7 from the bottom, the step of 3 to the middle inside it
        let up = Point3::new(10.0, 10.0, 7.0);
        assert_eq!(
            certified(&k, &b, &all, &all, s, &[up, mid], 10.0, 10.01).unwrap(),
            None
        );
        // and a good one
        assert!(certified(&k, &b, &all, &all, s, &[up, mid], 9.0, 9.01)
            .unwrap()
            .is_some());
    }

    /// A 20 mm block with every face flipped is still manifold, but faces inward: refused (a
    /// wall of 15 found a "room" outside it before).
    #[test]
    fn an_inside_out_body_is_refused() {
        use crate::topology::face::p1::flip_face_orientation;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        for f in brep_p1::faces(&b, None).unwrap() {
            flip_face_orientation(&mut b, f).unwrap();
        }
        let vol = crate::mass::integrator::properties::brep_volume_default(&k, &mut b, 1e-3);
        let r = shell_wall_room(&mut k, &mut b, &[], 15.0);
        assert!(
            matches!(r, Err(SolidError::InvalidInput { .. })),
            "{r:?} {vol:?}"
        );
    }

    /// A first ball exactly as far from the sample's face as its step: the computed gap is
    /// rounded up, never 0 though the bound meets the step (the step's own rounding).
    #[test]
    fn the_gap_is_rounded_up() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let all = brep_p1::faces(&b, None).unwrap();
        let s = Point3::new(10.0, 10.0, 0.0);
        let c0 = Point3::new(10.0, 10.0, 8.0);
        let Some(WallRoom::Room { gap, .. }) =
            certified(&k, &b, &all, &all, s, &[c0], 7.0, 7.5).unwrap()
        else {
            panic!("the witness certifies");
        };
        // (above 0 though the plane is exact: the bound carries its form's rounding)
        assert!(gap > 0.0 && gap < 1e-9, "{gap}");
    }

    /// The gap's rounding up: a step whose computed length equals the bound at its end (the
    /// unrounded difference 0) leaves a positive gap, at least the step's own rounding.
    #[test]
    fn a_step_as_long_as_its_bound_has_a_gap() {
        let g = gap_of(1.0, 1.0);
        assert!(g > 0.0, "{g}");
        assert_eq!(gap_of(1.0, 2.0), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
