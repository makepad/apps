
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-14 * (1.0 + b.abs())
    }

    #[test]
    fn a_right_angle_s_offsets_are_the_other_setbacks() {
        let c = ChamferDefinition::new(ChamferSize::Distances([1.0, 2.0]), 0.5 * PI).unwrap();
        let [r1, r2] = c.offsets().unwrap();
        assert!(close(r1, 2.0) && close(r2, 1.0), "{r1} {r2}");
        let back = ChamferDefinition::of_offsets([r1, r2], 0.5 * PI).unwrap();
        let [d1, d2] = back.setbacks();
        assert!(close(d1, 1.0) && close(d2, 2.0), "{d1} {d2}");
        assert!(c.holds([r1, r2]));
    }

    #[test]
    fn a_chord_s_setbacks_and_offsets() {
        // a chord of 1 on a square edge: setbacks 1/sqrt 2, offsets 1/sqrt 2
        let c = ChamferDefinition::new(ChamferSize::Chord(1.0), 0.5 * PI).unwrap();
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let [d1, d2] = c.setbacks();
        let [r1, r2] = c.offsets().unwrap();
        assert!(close(d1, h) && close(d2, h) && close(r1, h) && close(r2, h));
    }

    #[test]
    fn a_distance_and_angle_on_a_square_edge() {
        // 45 degrees on a square edge: the second setback is the first
        let c = ChamferDefinition::new(
            ChamferSize::DistanceAngle {
                distance: 2.0,
                angle: 0.25 * PI,
            },
            0.5 * PI,
        )
        .unwrap();
        let [d1, d2] = c.setbacks();
        assert!(close(d1, 2.0) && close(d2, 2.0), "{d1} {d2}");
        // 30 degrees: tan 30 times the first
        let c = ChamferDefinition::new(
            ChamferSize::DistanceAngle {
                distance: 3.0,
                angle: PI / 6.0,
            },
            0.5 * PI,
        )
        .unwrap();
        assert!(close(c.setbacks()[1], 3.0 * det::tan(PI / 6.0)));
    }

    #[test]
    fn the_normals_at_valid_chamfer_feet_can_meet_outside_an_acute_wedge() {
        let wedge = 35_f64.to_radians();
        let (s, c) = det::sin_cos(wedge);
        for size in [
            ChamferSize::Distances([0.5, 0.2]),
            ChamferSize::Distances([0.2, 0.5]),
            ChamferSize::Distances([0.5, 0.5 * c]),
            ChamferSize::DistanceAngle {
                distance: 0.5,
                angle: 15_f64.to_radians(),
            },
        ] {
            let chamfer = ChamferDefinition::new(size, wedge).unwrap();
            let [d1, d2] = chamfer.setbacks();
            let offsets @ [r1, r2] = chamfer.offsets().unwrap();
            // The feet are (d1 cos w, d1 sin w) and (d2, 0) in the section.
            // Adding each face's signed inward normal must reach the same point.
            assert!(close(d1 * c + r1 * s, d2));
            assert!(close(d1 * s - r1 * c, r2));
            assert!(r1 <= 0.0 || r2 <= 0.0);
            assert!(chamfer.holds(offsets.map(f64::abs)));
            assert!(!chamfer.holds([r1.abs(), -1.0]));
            let [back1, back2] = ChamferDefinition::of_offsets(offsets, wedge)
                .unwrap()
                .setbacks();
            assert!(close(back1, d1) && close(back2, d2));
        }
    }

    #[test]
    fn an_offset_changes_sign_when_the_normal_intersection_crosses_a_face() {
        // In a 60-degree wedge with d1 = 2 the centre crosses support 1 at d2 = 1.
        for (d2, side) in [(0.9, -1.0), (1.1, 1.0)] {
            let chamfer =
                ChamferDefinition::new(ChamferSize::Distances([2.0, d2]), PI / 3.0).unwrap();
            let [r1, r2] = chamfer.offsets().unwrap();
            assert_eq!(r1.signum(), side);
            assert!(r2 > 0.0);
        }
    }

    #[test]
    fn hostile_sizes_are_refused() {
        for (size, wedge) in [
            (ChamferSize::Distances([f64::NAN, 1.0]), 1.0),
            (ChamferSize::Distances([1.0, -1.0]), 1.0),
            (ChamferSize::Chord(0.0), 1.0),
            (ChamferSize::Chord(1.0), PI),
            (ChamferSize::Chord(1.0), f64::INFINITY),
            (
                ChamferSize::DistanceAngle {
                    distance: 1.0,
                    angle: 2.0,
                },
                2.0,
            ),
        ] {
            assert!(ChamferDefinition::new(size, wedge).is_err(), "{size:?}");
        }
        let mut chamfer =
            ChamferDefinition::new(ChamferSize::Distances([1.0, 1.0]), PI / 2.0).unwrap();
        chamfer.wedge = -chamfer.wedge;
        assert!(chamfer.offsets().is_err());
    }

    /// A distance and an angle held at a station are, at its wedge, the chamfer of the two
    /// setbacks they give there; their offsets' derivatives are the central differences.
    #[test]
    fn a_held_angle_s_offsets_are_its_setbacks_at_the_wedge() {
        for second in [false, true] {
            // (the angle is 34 degrees: at the first two wedges the chamfer leans back past
            // square to the other support, and the offset on the distance's is negative)
            for wedge in [35.0_f64, 55.0, 70.0, 87.0, 90.0, 120.0].map(f64::to_radians) {
                let (distance, angle) = (0.4, 0.6);
                let size = ChamferSize::DistanceAngle { distance, angle };
                let held = ChamferDefinition::new(size, wedge)
                    .unwrap()
                    .angle_at_every_station(second)
                    .unwrap();
                let own = distance * det::sin(angle) / det::sin(wedge + angle);
                let want = if second {
                    [own, distance]
                } else {
                    [distance, own]
                };
                assert_eq!(held.setbacks(), want);
                let station = held.station_size().unwrap();
                let p = -det::cos(wedge);
                let (r, dr) = station.offsets(p).unwrap();
                let by_setbacks = held.at_wedge(wedge).unwrap();
                assert_eq!(by_setbacks.station_size(), None);
                for (a, b) in r.into_iter().zip(by_setbacks.offsets().unwrap()) {
                    assert!(close(a, b), "{a} {b}");
                }
                assert_eq!(r[usize::from(second)] > 0.0, wedge + angle > PI / 2.0);
                let scale = station.scale(p).unwrap();
                assert_eq!(scale.radius, r[station.radius_support()]);
                assert_eq!(scale.d_radius, dr[station.radius_support()]);
                let h = 1e-6;
                let (up, down) = (
                    station.offsets(p + h).unwrap().0,
                    station.offsets(p - h).unwrap().0,
                );
                let (wider, sharper) = (
                    station.scale(p + h).unwrap().weights,
                    station.scale(p - h).unwrap().weights,
                );
                for i in 0..2 {
                    let slope = (up[i] - down[i]) / (2.0 * h);
                    assert!((slope - dr[i]).abs() < 1e-7, "{slope} {}", dr[i]);
                    assert!(close(scale.weights[i] * scale.radius, r[i]));
                    let slope = (wider[i] - sharper[i]) / (2.0 * h);
                    assert!((slope - scale.d_weights[i]).abs() < 1e-7);
                }
            }
        }
        // no chamfer meets both faces past pi less its angle, and from a right angle on no
        // offset is positive all along
        for (angle, wedge) in [(0.5, PI - 0.4), (1.7, 1.0)] {
            let held = HeldAngle {
                distance: 0.4,
                angle,
                second: false,
            };
            assert!(held.station_offsets(-det::cos(wedge)).is_err(), "{wedge}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
