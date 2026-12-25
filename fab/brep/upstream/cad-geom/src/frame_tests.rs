
    use super::*;

    type Axes = [[f64; 3]; 3];

    fn rows(a: Axes, b: Axes) -> Axes {
        a.map(|r| [0, 1, 2].map(|k| r[0] * b[0][k] + r[1] * b[1][k] + r[2] * b[2][k]))
    }
    fn about_z(a: f64) -> Axes {
        let (s, c) = (crate::det::sin(a), crate::det::cos(a));
        [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]
    }
    fn about_x(a: f64) -> Axes {
        let (s, c) = (crate::det::sin(a), crate::det::cos(a));
        [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]]
    }
    fn tilted(now: Axes, against: bool, tilt: f64) -> Axes {
        let [turn, spin] = tilt_turns(now, against, tilt).unwrap();
        let half = about_x(if against { std::f64::consts::PI } else { 0.0 });
        rows(
            rows(about_z(spin), about_x(tilt)),
            rows(half, about_z(turn)),
        )
    }

    #[test]
    fn a_tilt_turns_the_part_the_least_it_can() {
        // The least turn that takes one z to another is the angle between them. The trace of the
        // turn from the axes as they were to the tilted ones is 1 + 2 cos of its angle.
        let pi = std::f64::consts::PI;
        for against in [false, true] {
            for lean in [0.0, 1e-7, 1e-5, 1e-3, 0.4, 1.5, 3.0, pi] {
                for (turn, spin) in [(0.0, 0.0), (0.7, -1.9), (-2.8, 3.0), (pi, 0.0)] {
                    let now = rows(rows(about_z(spin), about_x(lean)), about_z(turn));
                    for degrees in [-150, -20, 0, 44, 45, 64, 90, 179, 180, 200, 330] {
                        let tilt = f64::from(degrees).to_radians();
                        let got = tilted(now, against, tilt);
                        let z = crate::det::cos(tilt) * if against { -1.0 } else { 1.0 };
                        assert!((got[2][2] - z).abs() < 1e-12, "{against} {lean} {degrees}");
                        let trace: f64 = got.iter().zip(&now).map(|(a, b)| dot(*a, *b)).sum();
                        let least = crate::det::acos(z.clamp(-1.0, 1.0)) - lean;
                        assert!(
                            ((trace - 1.0) / 2.0 - crate::det::cos(least)).abs() < 1e-6,
                            "{against}, lean {lean}, turn {turn}, spin {spin}, {degrees} deg"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_small_change_of_a_tilt_from_parallel_axes_is_a_small_turn() {
        // One degree more of tilt about one line moves a unit axis by at most 2 sin(0.5 deg).
        let most = 2.0 * crate::det::sin(0.5_f64.to_radians()) + 1e-9;
        for against in [false, true] {
            for facing in [0.0, std::f64::consts::PI] {
                for turned in (0..360).step_by(15) {
                    let now = rows(about_z(f64::from(turned).to_radians()), about_x(facing));
                    let at = |degrees: i32| tilted(now, against, f64::from(degrees).to_radians());
                    for degrees in 1..179 {
                        for (a, b) in at(degrees).into_iter().zip(at(degrees + 1)) {
                            let moved = length(sub(a, b));
                            assert!(
                                moved < most,
                                "{against} {facing} {turned}, {degrees} deg: {moved}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_tilt_of_numbers_that_are_not_finite_has_no_turns() {
        let now = about_z(0.3);
        assert_eq!(tilt_turns(now, true, f64::NAN), None);
        assert_eq!(tilt_turns(now, true, f64::INFINITY), None);
        assert_eq!(tilt_turns([[f64::NAN; 3]; 3], true, 0.5), None);
    }

    #[test]
    fn a_z_frame_is_proper_takes_the_shortest_turn_and_keeps_a_given_x() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        // Already +Z, a quarter turn onto +X, a half turn onto -Z, and an oblique axis.
        assert_eq!(
            z_frame([0.0, 0.0, 2.0], None).unwrap(),
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
        assert_eq!(
            z_frame([3.0, 0.0, 0.0], None).unwrap(),
            [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]
        );
        assert_eq!(
            z_frame([0.0, 0.0, -1.0], None).unwrap(),
            [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]
        );
        let oblique = z_frame([1.0, 1.0, 1.0], None).unwrap();
        assert!(proper_axes(oblique, 1e-12));
        // The shortest turn leaves Z × z where it is.
        let k = unit(cross([0.0, 0.0, 1.0], oblique[2])).unwrap();
        let turned =
            [0, 1, 2].map(|i| oblique[0][i] * k[0] + oblique[1][i] * k[1] + oblique[2][i] * k[2]);
        assert!(
            (0..3).all(|i| (turned[i] - k[i]).abs() < 1e-12),
            "{turned:?}"
        );
        // Just off -Z (2e-6 rad on x, 3e-6 rad on y), where 1 + c would cancel: still proper,
        // and its z is the z given.
        for z in [[2e-6, 0.0, -1.0], [0.0, 3e-6, -1.0]] {
            let near = z_frame(z, None).unwrap();
            assert!(proper_axes(near, 1e-12), "{z:?}: {near:?}");
            let (_, unit_z) = length_and_unit(z).unwrap();
            assert!(
                (0..3).all(|i| (near[2][i] - unit_z[i]).abs() < 1e-15),
                "{z:?}: {near:?}"
            );
        }
        // A given x: its part across z.
        let given = z_frame([0.0, 0.0, 1.0], Some([1.0, 1.0, 5.0])).unwrap();
        assert!(proper_axes(given, 1e-12));
        assert!(
            (given[0][0] - s).abs() < 1e-12
                && (given[0][1] - s).abs() < 1e-12
                && given[0][2] == 0.0
        );
        assert_eq!(z_frame([0.0; 3], None), Err(ZFrameRefused::NoZ));
        assert_eq!(z_frame([f64::NAN, 0.0, 1.0], None), Err(ZFrameRefused::NoZ));
        assert_eq!(
            z_frame([0.0, 0.0, 1.0], Some([0.0; 3])),
            Err(ZFrameRefused::NoX)
        );
        assert_eq!(
            z_frame([0.0, 0.0, 1.0], Some([0.0, 0.0, -3.0])),
            Err(ZFrameRefused::XAlongZ)
        );
    }

    #[test]
    fn a_frame_is_proper_and_keeps_its_first_axis() {
        let axes = frame([2.0, 0.0, 0.0], [1.0, 3.0, 0.0]).unwrap();
        assert_eq!(axes, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        assert!(proper_axes(axes, 1e-12));
        assert!(!proper_axes([axes[1], axes[0], axes[2]], 1e-12));
        assert!(frame([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]).is_none());
        assert!(frame([1e-10, 0.0, 0.0], [0.0, 1.0, 0.0]).is_none());
        assert!(!proper_axes(axes, 1.0));
    }

    #[test]
    fn an_ellipse_has_its_major_direction_and_the_normal_crossed_with_it() {
        let (x, y, radius) =
            ellipse_axes([1.0, 2.0, 3.0], [1.0, 9.0, 3.0], [0.0, 0.0, 2.0]).unwrap();
        assert_eq!((x, y, radius), ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], 7.0));
        assert!(ellipse_axes([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], [0.0, 0.0, 1.0]).is_none());
        assert!(ellipse_axes([1.0, 2.0, 3.0], [1.0, 9.0, 3.0], [0.0; 3]).is_none());
    }

    #[test]
    fn transport_turns_a_perpendicular_with_its_tangent() {
        let x = transport([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]).unwrap();
        assert!(dot(x, [0.0, 0.0, -1.0]) > 1.0 - 1e-15);
        assert_eq!(
            transport([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]),
            Err(TransportRefused::Reverses)
        );
        assert_eq!(
            transport([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
            Err(TransportRefused::LostPerpendicular)
        );
    }

    #[test]
    fn transport_just_short_of_reversing_is_the_exact_turn() {
        // a = +Z turned by pi - eps about +Y onto b = (sin eps, 0, -cos eps). The turn takes
        // +X to (cos(pi - eps), 0, -sin(pi - eps)) = (b_z, 0, -b_x) and leaves +Y, so u = (X + Y)
        // / sqrt 2 goes to ((b_z, 0, -b_x) + Y) / sqrt 2, written from b's own components. With
        // 1 + a · b ~ eps² / 2 down to 1e-10, that sum keeps only ~6 digits and the old form was
        // off by up to ~1e-6; the |a × b|² / (1 - a · b) form keeps it to rounding.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let u = [s, s, 0.0];
        let mut worst = 0.0_f64;
        for i in 0..200 {
            let eps = 1.5e-5 + f64::from(i) * 1.3e-7;
            let b = unit([crate::det::sin(eps), 0.0, -crate::det::cos(eps)]).unwrap();
            assert!(dot([0.0, 0.0, 1.0], b) >= -1.0 + 1e-10, "{eps}");
            let carried = transport(u, [0.0, 0.0, 1.0], b).unwrap();
            let expected = unit([s * b[2], s, -s * b[0]]).unwrap();
            worst = worst.max(length(sub(carried, expected)));
            assert!(dot(carried, b).abs() < 1e-15, "{eps}: {carried:?}");
        }
        assert!(worst < 1e-12, "worst {worst:e}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
