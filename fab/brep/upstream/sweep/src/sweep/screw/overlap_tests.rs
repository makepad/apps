
    use super::*;
    use crate::error::SolidError;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::kernel::Kernel;
    use crate::math::{Point3, Vec3};
    use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
    use crate::primitive::api_curves::create_line_segment;
    use Class::{In, Opp, Out, Same};

    /// Corners `(z, r)` of a polygon section in the XZ plane about Z, its sides in order.
    fn polygon(zr: &[(f64, f64)]) -> Vec<Curve> {
        zr.iter()
            .zip(zr.iter().cycle().skip(1))
            .map(|(&(az, ar), &(bz, br))| {
                Curve::from(
                    create_line_segment(Point3::new(ar, 0.0, az), Point3::new(br, 0.0, bz))
                        .unwrap(),
                )
            })
            .collect()
    }

    /// A circle of `radius` centred at `(z, r)` in the XZ plane.
    fn round(z: f64, r: f64, radius: f64) -> Vec<Curve> {
        let frame = Axis2Placement::new(Point3::new(r, 0.0, z), Vec3::X, Vec3::Z);
        let c = BSplineCurve::create_circle_segment(
            3,
            &frame,
            radius,
            0.0,
            360.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        vec![Curve::from(c)]
    }

    fn arrange_on(profile: &[Curve], pitch: f64, turns: f64) -> Result<Option<Section>> {
        arrange(
            &Kernel::default(),
            profile,
            Point3::ZERO,
            Vec3::Z,
            Vec3::X,
            pitch,
            turns,
            1e-6,
        )
    }

    /// The arc's start and end as fractions of its curve's natural interval.
    fn fractions(profile: &[Curve], arc: &Arc) -> (f64, f64) {
        let iv = bspline_of(&profile[arc.curve]).unwrap().natural_interval();
        let span = iv.max() - iv.min();
        ((arc.from - iv.min()) / span, (arc.to - iv.min()) / span)
    }

    #[test]
    fn the_issues_trapezoid_is_arranged_against_its_neighbours() {
        let r_star = 3.4 / 0.55;
        let t_star = (8.0 - r_star) / 2.0;
        let profile = polygon(&[(-1.3, 8.0), (-0.7, 8.0), (-0.15, 6.0), (-1.85, 6.0)]);
        let section = arrange_on(&profile, 1.6, 8.0).unwrap().unwrap();
        assert_eq!(section.reach(), 1);
        // curve, arc as fractions of its line, class against +1 and against -1
        let expected = [
            (0, 0.0, 1.0, Out, Out),
            (1, 0.0, t_star, Out, Out),
            (1, t_star, 1.0, In, Out),
            (2, 0.0, 0.1 / 1.7, Same, Out),
            (2, 0.1 / 1.7, 1.6 / 1.7, Out, Out),
            (2, 1.6 / 1.7, 1.0, Out, Same),
            (3, 0.0, 1.0 - t_star, Out, In),
            (3, 1.0 - t_star, 1.0, Out, Out),
        ];
        assert_eq!(section.arcs().len(), expected.len());
        for (i, (arc, &(curve, f0, f1, plus, minus))) in
            section.arcs().iter().zip(expected.iter()).enumerate()
        {
            assert_eq!(arc.curve, curve, "arc {i}");
            let (a, b) = fractions(&profile, arc);
            assert!(
                (a - f0).abs() < 1e-12 && (b - f1).abs() < 1e-12,
                "arc {i}: {a} {b}"
            );
            assert_eq!(section.class(i, 1).unwrap(), plus, "arc {i} against +1");
            assert_eq!(section.class(i, -1).unwrap(), minus, "arc {i} against -1");
        }
        // the right flank's lower arc is covered by the copy above it, the bottom's first arc
        // is shared with the copy above it (one face, owned by the earlier sheet)
        assert!(!section.exposed(2, 1, 1).unwrap());
        assert!(section.exposed(2, 1, 0).unwrap());
        assert!(section.exposed(3, 1, 1).unwrap());
        assert!(!section.exposed(5, 1, 1).unwrap());
        assert!(section.exposed(5, 0, 1).unwrap());
        assert!(section.closes(1, 1).is_ok());
        assert!(section.closes(0, 1).is_ok());
        assert!(section.closes(1, 0).is_ok());
        let mut start_cap = section.cap(true, 1).unwrap();
        start_cap.sort_unstable();
        assert_eq!(
            start_cap,
            vec![(0, 0), (1, 0), (4, 0), (5, 0), (6, 0), (6, 1), (7, 0)]
        );
    }

    #[test]
    fn a_section_narrower_than_the_pitch_has_no_arrangement() {
        let profile = polygon(&[(-1.3, 8.0), (-0.7, 8.0), (-0.2875, 6.5), (-1.7125, 6.5)]);
        assert!(arrange_on(&profile, 1.6, 8.0).unwrap().is_none());
    }

    #[test]
    fn a_square_one_pitch_wide_meets_its_neighbour_flank_to_flank() {
        let profile = polygon(&[(0.0, 5.0), (1.0, 5.0), (1.0, 6.0), (0.0, 6.0)]);
        let section = arrange_on(&profile, 1.0, 3.0).unwrap().unwrap();
        assert_eq!(section.reach(), 1);
        let classes: Vec<(usize, Class, Class)> = section
            .arcs()
            .iter()
            .enumerate()
            .map(|(i, a)| {
                (
                    a.curve,
                    section.class(i, 1).unwrap(),
                    section.class(i, -1).unwrap(),
                )
            })
            .collect();
        assert_eq!(
            classes,
            vec![(0, Out, Out), (1, Opp, Out), (2, Out, Out), (3, Out, Opp)]
        );
        assert!(section.closes(1, 1).is_ok());
        let mut start_cap = section.cap(true, 1).unwrap();
        start_cap.sort_unstable();
        assert_eq!(start_cap, vec![(0, 0), (1, 0), (2, 0), (3, 0)]);
    }

    #[test]
    fn flanks_within_tolerance_of_a_neighbouring_turn_are_arranged() {
        // The square's axial extent is one pitch less half the tolerance, so its right flank
        // lies within tol of the left flank of the turn one pitch up: the two turns meet flank
        // to flank. The candidate bound must count that meeting, floor((h + tol) / pitch) = 1,
        // not return no arrangement at floor(h / pitch) = 0.
        let tol = 1e-6;
        let right = 1.0 - tol / 2.0;
        let profile = polygon(&[(0.0, 5.0), (right, 5.0), (right, 6.0), (0.0, 6.0)]);
        let section = arrange_on(&profile, 1.0, 3.0)
            .unwrap()
            .expect("flanks within tolerance of a neighbour must be arranged");
        assert_eq!(section.reach(), 1);
        for (i, arc) in section.arcs().iter().enumerate() {
            if arc.curve == 1 {
                assert_eq!(
                    section.class(i, 1).unwrap(),
                    Opp,
                    "right flank arc {i} against +1"
                );
            }
            if arc.curve == 3 {
                assert_eq!(
                    section.class(i, -1).unwrap(),
                    Opp,
                    "left flank arc {i} against -1"
                );
            }
        }
    }

    #[test]
    fn a_notch_end_cap_keeps_the_wall_that_the_exposed_rule_gives_the_stretch_to() {
        // Section: z in [0, 3], r in [5, 8] minus the notch z in [1, 2.5], r in [7, 8]; pitch 1,
        // three turns. The notch bottom is curve 4, from (z, r) = (2.5, 7) to (1, 7), cut at
        // z = 2 and z = 1.5 by the copies of the notch walls: C = fractions [0, 1/3] (z in
        // [2, 2.5]) and A = fractions [2/3, 1] (z in [1, 1.5]).
        // Copies: C is Same with the copy one pitch up (z in [2, 3.5] holds the same stretch,
        // material below) and Out with the copy one pitch down; A is Same with the copy one
        // pitch down and In with the copy one pitch up. So A - 1 and C - 2 are one stretch,
        // z in [0, 0.5] at r = 7, material below. exposed() gives a Same stretch to the copy
        // with n > 0, so the owner is the wall whose Same copy is +1: C - 2, not A - 1. The end
        // cap (start = false, two copies) must keep (C, -2) and drop (A, -1).
        let profile = polygon(&[
            (0.0, 5.0),
            (3.0, 5.0),
            (3.0, 8.0),
            (2.5, 8.0),
            (2.5, 7.0),
            (1.0, 7.0),
            (1.0, 8.0),
            (0.0, 8.0),
        ]);
        let section = arrange_on(&profile, 1.0, 3.0).unwrap().unwrap();
        assert_eq!(section.reach(), 3);
        let on_notch = |f0: f64, f1: f64| {
            section
                .arcs()
                .iter()
                .position(|arc| {
                    let (a, b) = fractions(&profile, arc);
                    arc.curve == 4 && (a - f0).abs() < 1e-9 && (b - f1).abs() < 1e-9
                })
                .unwrap()
        };
        let c = on_notch(0.0, 1.0 / 3.0);
        let a = on_notch(2.0 / 3.0, 1.0);
        assert_eq!(section.class(c, 1).unwrap(), Same);
        assert_eq!(section.class(c, -1).unwrap(), Out);
        assert_eq!(section.class(a, -1).unwrap(), Same);
        assert_eq!(section.class(a, 1).unwrap(), In);
        let cap = section.cap(false, 2).unwrap();
        assert!(cap.contains(&(c, -2)), "end cap {cap:?}");
        assert!(!cap.contains(&(a, -1)), "end cap {cap:?}");
    }

    #[test]
    fn round_wires_that_only_touch_are_refused() {
        // a circle of radius 1 at r = 10, pitch 2: each turn touches the next along a line
        let section = arrange_on(&round(0.0, 10.0, 1.0), 2.0, 3.0)
            .unwrap()
            .unwrap();
        assert_eq!(section.reach(), 1);
        match section.closes(1, 1) {
            Err(SolidError::InvalidInput { reason, .. }) => assert_eq!(
                reason,
                "neighbouring turns touch along a line without overlapping: the result would not be a solid"
            ),
            other => panic!("expected the touch refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_touch_inside_a_third_turn_is_no_refusal() {
        // a circle of radius 2 at r = 20, pitch 1: the fourth neighbour touches it, and the
        // turns in between cover that touch
        let section = arrange_on(&round(0.0, 20.0, 2.0), 1.0, 6.0)
            .unwrap()
            .unwrap();
        assert_eq!(section.reach(), 4);
        assert!(section.closes(4, 1).is_ok());
        assert!(section.closes(2, 3).is_ok());
    }

    #[test]
    fn closes_uses_relative_shift_across_turns_near_tolerance() {
        // H = 0.5, pitch = 0.49999 at tol = 1e-5: 0.5 - 0.49999 rounds to slightly over 1e-5, so
        // the overlap cut is kept. Shifting both ends independently by m * pitch before subtracting
        // cancels across turns and misclassifies the kept corner as a line touch.
        let profile = polygon(&[(0.0, 6.0), (0.0, 9.0), (0.5, 9.0), (0.5, 6.0)]);
        let section = arrange(
            &Kernel::default(),
            &profile,
            Point3::ZERO,
            Vec3::Z,
            Vec3::X,
            0.49999,
            3.0,
            1e-5,
        )
        .unwrap()
        .unwrap();
        assert_eq!(section.reach(), 1);
        assert!(section.min_arc_span() > 1e-5);
        assert!(section.closes(2, 2).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
