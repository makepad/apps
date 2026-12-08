
    use super::*;

    #[test]
    fn selection_frames_preserve_differential_orientation_across_scales() {
        // S(u,v) = (2u, 3v, uv) at (1/2,1/2).
        let du = Vec3::new(2.0, 0.0, 0.5);
        let dv = Vec3::new(0.0, 3.0, 0.5);
        let frame = selection_frame(du, dv, [1.0, 0.0]).unwrap();
        assert!(affine_fit::proper_axes(frame, 1e-12));
        assert!(frame[0].distance(du / du.length()) < 1e-12);
        let normal = du.cross(dv);
        assert!(frame[2].distance(normal / normal.length()) < 1e-12);
        for (u_scale, v_scale) in [(1e-240, 1e-240), (1e240, 1e240), (1e-240, 1e240)] {
            let actual = selection_frame(du * u_scale, dv * v_scale, [1.0, 0.0]).unwrap();
            assert!(actual
                .into_iter()
                .zip(frame)
                .all(|(a, b)| a.distance(b) < 1e-12));
        }
        let reversed = selection_frame(du, dv, [-1.0, 0.0]).unwrap();
        assert!(reversed[0].distance(-frame[0]) < 1e-12);
        assert!(reversed[1].distance(-frame[1]) < 1e-12);
        assert!(reversed[2].distance(frame[2]) < 1e-12);
        let swapped = selection_frame(dv, du, [0.0, 1.0]).unwrap();
        assert!(swapped[0].distance(frame[0]) < 1e-12);
        assert!(swapped[2].distance(-frame[2]) < 1e-12);
    }

    #[test]
    fn selection_frames_refuse_singular_and_nonfinite_directions() {
        for (du, dv) in [
            (Vec3::ZERO, Vec3::Y),
            (Vec3::X, Vec3::X),
            (Vec3::X, Vec3::new(1.0, 1e-10, 0.0)),
            (Vec3::new(f64::NAN, 0.0, 0.0), Vec3::Y),
            (Vec3::X, Vec3::new(0.0, f64::INFINITY, 0.0)),
        ] {
            assert!(selection_frame(du, dv, [1.0, 0.0]).is_none());
        }
        assert!(selection_frame(Vec3::X, Vec3::Y, [0.0, 0.0]).is_none());
        assert!(selection_frame(Vec3::X, Vec3::Y, [f64::NAN, 1.0]).is_none());
        assert!(selection_axes(Vec3::Z, Vec3::Z).is_none());
    }
    #[test]
    fn evaluates_a_weighted_corner_in_its_rigid_placement() {
        let knots = [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]];
        let controls = [
            [0.0, 0.0, 0.0, 1.0],
            [4.0, 0.0, 0.0, 2.0],
            [0.0, 3.0, 0.0, 1.0],
            [4.0, 6.0, 0.0, 2.0],
        ];
        let placement = Transform::from_axes(Vec3::Y, Vec3::Z, Vec3::X, Vec3::new(9.0, 8.0, 7.0));
        let at = |uv| fitted_station([1, 1], &knots, [2, 2], &controls, uv, &placement, |p| *p);
        assert_eq!(at([1.0, 1.0]), Some(Vec3::new(9.0, 10.0, 10.0)));
        assert_eq!(at([1.1, 1.0]), None);
        assert_eq!(
            continued_control(Vec3::Z, Vec3::X, Vec3::X + Vec3::Y),
            Vec3::Y + Vec3::Z
        );
    }

    #[test]
    fn ordered_controls_follow_positive_scale_and_translation_but_refuse_direction_reversal() {
        let saved = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ZERO];
        let current = saved.map(|p| p * 2.0 + Vec3::new(12.0, -10.0, 1.0));
        assert!(controls_follow(saved.into_iter(), current.into_iter()));
        assert!(!controls_follow(
            saved.into_iter(),
            current.into_iter().rev()
        ));
    }

    #[test]
    fn reversed_rims_have_one_phase_and_coincident_edges_are_ambiguous() {
        let a = [
            [Vec3::ZERO, Vec3::X],
            [Vec3::X, Vec3::Y],
            [Vec3::Y, Vec3::ZERO],
        ];
        let b = [
            [Vec3::Y, Vec3::X],
            [Vec3::X, Vec3::ZERO],
            [Vec3::ZERO, Vec3::Y],
        ];
        assert!(matches!(
            reversed_rim_phase(&a, &b, 1e-7),
            RimPhase::Unique(1)
        ));
        assert!(matches!(
            reversed_rim_phase(&a, &a, 1e-7),
            RimPhase::Missing
        ));
        let repeated = [[Vec3::ZERO, Vec3::ZERO]; 3];
        assert!(matches!(
            reversed_rim_phase(&repeated, &repeated, 1e-7),
            RimPhase::Ambiguous
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
