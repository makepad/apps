
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn plane(x: f64, y: f64, z: f64) -> FaceRun {
        FaceRun::Plane {
            normal: v(x, y, z).unitize().unwrap(),
            slope: 1.0,
        }
    }

    fn axis(x: f64, y: f64, z: f64) -> FaceRun {
        FaceRun::Axis {
            axis: v(x, y, z),
            slope: 1.0,
        }
    }

    /// The directions of `runs`' candidates, checking the search was decided.
    fn found(runs: &[FaceRun]) -> Vec<(Vec3, StraightBy)> {
        let got = straight_candidates(runs);
        assert!(got.complete, "{got:?}");
        got.directions
    }

    /// Two planes that are not parallel give their cross product first, whatever the order and
    /// sense of the runs; a cylinder's axis comes after (once); parallel planes alone give nothing.
    #[test]
    fn a_plane_pair_comes_before_an_axis_in_any_order_and_sense() {
        let runs = [
            plane(1.0, 0.0, 0.0),
            FaceRun::Other,
            plane(0.0, 1.0, 0.0),
            axis(0.0, 0.0, -1.0),
        ];
        let got = found(&runs);
        // the axis is the pair's direction, so it is not listed again
        assert_eq!(
            got,
            vec![(v(0.0, 0.0, 1.0), StraightBy::Planes(2, 0))],
            "{got:?}"
        );
        let flipped = [
            axis(0.0, 0.0, 1.0),
            plane(0.0, -1.0, 0.0),
            plane(-1.0, 0.0, 0.0),
        ];
        let got = found(&flipped);
        assert_eq!(got.first().map(|c| c.0), Some(v(0.0, 0.0, 1.0)), "{got:?}");
        // parallel planes and a cylinder: the cylinder's axis
        let round = [
            plane(0.0, 1.0, 0.0),
            axis(0.0, 0.0, -1.0),
            plane(0.0, -1.0, 0.0),
        ];
        assert_eq!(found(&round), vec![(v(0.0, 0.0, 1.0), StraightBy::Axis(1))]);
        // parallel planes only: nothing
        let flat = [plane(0.0, 1.0, 0.0), plane(0.0, 1.0, 1e-13)];
        assert!(found(&flat).is_empty());
    }

    /// brett19's runs (+x, +y, -x) on #22066: flipping the first and last senses changes neither
    /// the direction nor the faces it names (no negative zero sorts ahead of a zero).
    #[test]
    fn a_flipped_sense_names_the_same_faces() {
        let runs = [
            plane(1.0, 0.0, 0.0),
            plane(0.0, 1.0, 0.0),
            plane(-1.0, 0.0, 0.0),
        ];
        let flipped = [
            plane(-1.0, 0.0, 0.0),
            plane(0.0, 1.0, 0.0),
            plane(1.0, 0.0, 0.0),
        ];
        let got = found(&runs);
        assert_eq!(found(&flipped), got);
        assert_eq!(got, vec![(v(0.0, 0.0, 1.0), StraightBy::Planes(1, 0))]);
    }

    /// brett19's three faces on #22066, each tilted off square to y by 0.9 of its band: y is in
    /// every band, the cross product of the two furthest from parallel is not (the third strays
    /// along it by twice its band), so the next candidate is a direction inside every band.
    #[test]
    fn a_direction_inside_every_band_follows_a_pair_outside_one() {
        let slope = 1e-5 / (2.0 * 10.0 * 2.0_f64.sqrt());
        let alpha = 0.9 * slope;
        let band = |n: Vec3| FaceRun::Plane {
            normal: n.unitize().unwrap(),
            slope,
        };
        let runs = [
            band(v(0.0, alpha, 1.0)),
            band(v(1.0, alpha, 0.0)),
            band(v(1.0, -alpha, 1.0)),
        ];
        assert!(inside(v(0.0, 1.0, 0.0), &runs));
        let got = found(&runs);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(!inside(got[0].0, &runs), "{got:?}");
        assert_eq!(got[1].1, StraightBy::Bands);
        assert!(inside(got[1].0, &runs), "{got:?}");
        assert!((got[1].0.length() - 1.0).abs() < 4.0 * f64::EPSILON);
        // the same planes with bands too narrow to meet: proved that no direction is inside them
        let narrow: Vec<FaceRun> = runs
            .iter()
            .map(|r| match *r {
                FaceRun::Plane { normal, .. } => FaceRun::Plane {
                    normal,
                    slope: 0.3 * alpha,
                },
                other => other,
            })
            .collect();
        assert_eq!(found(&narrow).len(), 1);
        // a cylinder whose axis leans off the planes' direction by half its band
        let lean = 0.5 * slope;
        let cylinder = [
            band(v(0.0, alpha, 1.0)),
            band(v(1.0, alpha, 0.0)),
            FaceRun::Axis {
                axis: v(lean, 1.0, 0.0).unitize().unwrap(),
                slope,
            },
        ];
        let got = found(&cylinder);
        let bands = got.iter().find(|c| c.1 == StraightBy::Bands);
        assert!(bands.is_some_and(|c| inside(c.0, &cylinder)), "{got:?}");
    }

    /// brett19's lens on #22066: planes square to x and y and a cylinder, bands 1e-6, the
    /// cylinder's axis leaning off z towards the planes' corner so that its disc reaches the
    /// corner at f of its band (f = 0.93, 0.96, 0.99), the whole turned about z through 64
    /// angles. Every one has a direction inside every band, and the search finds one.
    #[test]
    fn a_cylinder_band_meeting_two_plane_bands_in_a_lens_is_found_at_every_turn() {
        let (s, t) = (1e-6, 1e-6);
        for f in [0.93, 0.96, 0.99] {
            let reach = s + f * t * FRAC_1_SQRT_2;
            for k in 0..64 {
                let turn = TAU * f64::from(k) / 64.0;
                let (sin, cos) = det::sin_cos(turn);
                let at = |x: f64, y: f64, z: f64| v(cos * x - sin * y, sin * x + cos * y, z);
                let runs = [
                    FaceRun::Plane {
                        normal: at(1.0, 0.0, 0.0),
                        slope: s,
                    },
                    FaceRun::Plane {
                        normal: at(0.0, 1.0, 0.0),
                        slope: s,
                    },
                    FaceRun::Axis {
                        axis: at(reach, reach, 1.0).unitize().unwrap(),
                        slope: t,
                    },
                ];
                let got = found(&runs);
                let bands = got.iter().find(|c| c.1 == StraightBy::Bands);
                assert!(
                    bands.is_some_and(|c| inside(c.0, &runs)),
                    "f {f}, turn {k}: {got:?}"
                );
            }
        }
    }

    /// `n` planes, each tilted off square to y by 0.9 of its band, their normals spread round y.
    fn tilted(n: u32) -> Vec<FaceRun> {
        let slope = 1e-5 / (2.0 * 10.0 * 2.0_f64.sqrt());
        (0..n)
            .map(|k| {
                let (sin, cos) = det::sin_cos(TAU * f64::from(k) / f64::from(n));
                FaceRun::Plane {
                    normal: v(cos, 0.9 * slope, sin).unitize().unwrap(),
                    slope,
                }
            })
            .collect()
    }

    /// brett19's 33 and 40 tilted planes on #22066 are searched and found; past the search's
    /// constraints the candidates say the search was not decided, not that no direction is.
    #[test]
    fn many_tilted_planes_are_found_and_past_the_budget_undecided() {
        for n in [3, 16, 33, 40] {
            let runs = tilted(n);
            let got = found(&runs);
            let bands = got.iter().find(|c| c.1 == StraightBy::Bands);
            assert!(bands.is_some_and(|c| inside(c.0, &runs)), "{n}: {got:?}");
        }
        let runs = tilted(60);
        let got = straight_candidates(&runs);
        assert!(!got.complete, "{got:?}");
        assert!(
            got.directions.iter().all(|c| c.1 != StraightBy::Bands),
            "{got:?}"
        );
    }

    /// Whether `runs`' candidates were decided and one of them is inside every band.
    fn one_inside(runs: &[FaceRun]) -> bool {
        let got = straight_candidates(runs);
        got.complete && got.directions.iter().any(|c| inside(c.0, runs))
    }

    /// brett19's runs on #22066 (review of 84964e53), each with a direction inside every band
    /// that the search missed: a 106 mm plane and two cylinders (refused as not straight), two
    /// planes a hair from parallel and a third (refused), and a plane and a cylinder (undecided).
    /// The search now finds one in each: a plane's strip with a cylinder's disc, and three lines
    /// nearly dependent, are tried.
    #[test]
    fn brett19_s_runs_with_a_direction_find_one() {
        let unit = |x: f64, y: f64, z: f64| v(x, y, z).unitize().unwrap();
        let plane = |normal: Vec3, slope: f64| FaceRun::Plane { normal, slope };
        let round = |axis: Vec3, slope: f64| FaceRun::Axis { axis, slope };
        let two_cylinders = [
            plane(
                unit(
                    0.962_086_425_830_913_4,
                    0.272_744_769_392_735_06,
                    -8.956_549_741_183_395e-7,
                ),
                4.714e-8,
            ),
            round(v(0.0, 0.0, 1.0), 1e-6),
            round(
                unit(4.168_275_780_491_783e-7, -9.927_491_530_186_688e-7, 1.0),
                1.2708e-6,
            ),
        ];
        assert!(inside(unit(9.817e-7, -1.790e-7, 1.0), &two_cylinders));
        assert!(
            one_inside(&two_cylinders),
            "{:?}",
            straight_candidates(&two_cylinders)
        );
        for (lean, slope) in [
            (1e-10, 1e-12),
            (4e-10, 2e-11),
            (1e-9, 1e-11),
            (1e-10, 1e-13),
        ] {
            let (sin, cos) = det::sin_cos(lean);
            let near = [
                plane(unit(1.0, 0.1, 0.0), slope),
                plane(unit(cos, 0.1, sin), slope),
                plane(unit(0.0, 0.05, 1.0), 0.1),
            ];
            assert!(inside(unit(-0.1, 1.0, 0.0), &near));
            assert!(
                one_inside(&near),
                "{lean} {slope}: {:?}",
                straight_candidates(&near)
            );
        }
        let two = [
            plane(unit(0.0, 1.0, 7e-7), 2e-7),
            round(v(0.0, 0.0, 1.0), 1e-6),
        ];
        assert!(inside(unit(0.0, -7e-7, 1.0), &two));
        assert!(one_inside(&two), "{:?}", straight_candidates(&two));
    }

    /// A plane's strip that misses a cylinder's disc, by far or by half its width: proved that
    /// no direction is inside both (decided, and no direction found).
    #[test]
    fn a_strip_missing_a_cylinder_s_disc_is_proved_to_have_none() {
        for off in [7e-6, 1.3e-6] {
            let runs = [
                FaceRun::Plane {
                    normal: v(0.0, 1.0, off).unitize().unwrap(),
                    slope: 2e-7,
                },
                FaceRun::Axis {
                    axis: v(0.0, 0.0, 1.0),
                    slope: 1e-6,
                },
            ];
            let got = found(&runs);
            assert!(got.iter().all(|c| !inside(c.0, &runs)), "{off}: {got:?}");
        }
    }

    /// brett19 on #22066 (reviews of 39d1970a and ea07889d): bands the search cannot settle are
    /// never proved to have none. A plane's strip and a cylinder's disc missing each other by
    /// 3e-13 at slopes of 2e-7 and 1e-6 meet only inside the widening to what `face_straying`
    /// accepts (`accepted`'s margins): undecided, and no direction is inside both. At slopes of 0.01
    /// and 0.05, 5e-5 apart, they meet on the unit sphere (the witness below) but not in the chart's
    /// unnormalised rows, where `enough` takes `|d| >= 1`: undecided, or a direction found inside
    /// both, never decided with none inside. Without the widening, without `g` and the rounding
    /// terms, or without the certificate, one of them is decided with none inside.
    #[test]
    fn bands_that_meet_only_inside_the_widening_are_undecided() {
        let runs = |slope: f64, t: f64, gap: f64| {
            [
                FaceRun::Plane {
                    normal: v(0.0, 1.0, slope + t + gap).unitize().unwrap(),
                    slope,
                },
                FaceRun::Axis {
                    axis: v(0.0, 0.0, 1.0),
                    slope: t,
                },
            ]
        };
        let tight = runs(2e-7, 1e-6, 3e-13);
        let got = straight_candidates(&tight);
        assert!(!got.complete, "{got:?}");
        assert!(
            got.directions.iter().all(|c| !inside(c.0, &tight)),
            "{got:?}"
        );
        let wide = runs(0.01, 0.05, 5e-5);
        assert!(inside(v(0.0, -0.05, (1.0_f64 - 0.0025).sqrt()), &wide));
        let got = straight_candidates(&wide);
        assert!(
            !got.complete || got.directions.iter().any(|c| inside(c.0, &wide)),
            "{got:?}"
        );
    }

    /// brett19 on #22066 (review of 39d1970a): a cylinder whose axis is 70° off the plane pair's
    /// direction, all three bands narrow, is proved to have no direction inside them all, by the
    /// axis's angle alone.
    #[test]
    fn an_axis_far_off_the_pair_is_proved_to_have_none() {
        let (sin, cos) = det::sin_cos(70.0_f64.to_radians());
        let runs = [
            FaceRun::Plane {
                normal: v(1.0, 0.0, 0.0),
                slope: 1e-6,
            },
            FaceRun::Plane {
                normal: v(0.0, 1.0, 0.0),
                slope: 1e-6,
            },
            FaceRun::Axis {
                axis: v(sin, 0.0, cos),
                slope: 1e-6,
            },
        ];
        let got = found(&runs);
        assert!(got.iter().all(|c| !inside(c.0, &runs)), "{got:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
