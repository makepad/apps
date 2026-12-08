
    //! Tests for profile-segment placement and the loft it feeds.

    use super::*;
    use solidcore_record::profile::Seg2;

    /// A 60 x 40 rounded rectangle (corner radius 8), closed, from the middle of its bottom
    /// line: Pappus' length 2 (44 + 24) + 4 (pi/2) 8.
    fn rounded_rectangle() -> (Vec<Curve>, f64) {
        let line = |a: [f64; 3], b: [f64; 3]| Curve::Line { start: a, end: b };
        let arc = |c: [f64; 3], r: [f64; 3]| Curve::Arc {
            center: c,
            axis: [0.0, 0.0, 1.0],
            reference: r,
            radius: 8.0,
            start: 0.0,
            end: std::f64::consts::FRAC_PI_2,
        };
        let path = vec![
            line([0.0, -20.0, 0.0], [22.0, -20.0, 0.0]),
            arc([22.0, -12.0, 0.0], [0.0, -1.0, 0.0]),
            line([30.0, -12.0, 0.0], [30.0, 12.0, 0.0]),
            arc([22.0, 12.0, 0.0], [1.0, 0.0, 0.0]),
            line([22.0, 20.0, 0.0], [-22.0, 20.0, 0.0]),
            arc([-22.0, 12.0, 0.0], [0.0, 1.0, 0.0]),
            line([-30.0, 12.0, 0.0], [-30.0, -12.0, 0.0]),
            arc([-22.0, -12.0, 0.0], [-1.0, 0.0, 0.0]),
            line([-22.0, -20.0, 0.0], [0.0, -20.0, 0.0]),
        ];
        (path, 2.0 * (44.0 + 24.0) + 16.0 * PI)
    }

    /// A `w` x `h` rectangle round the path's start (0, -20, 0), square to it, either way round.
    fn rectangle(w: f64, h: f64, backwards: bool) -> Vec<Curve> {
        let (y, z) = (w / 2.0, h / 2.0);
        let mut p = [
            [0.0, -20.0 - y, -z],
            [0.0, -20.0 + y, -z],
            [0.0, -20.0 + y, z],
            [0.0, -20.0 - y, z],
        ];
        if backwards {
            p.reverse();
        }
        (0..4)
            .map(|i| Curve::Line {
                start: p[i],
                end: p[(i + 1) % 4],
            })
            .collect()
    }

    /// A 4 x 3 rectangle with a 2 x 1 hole swept round a closed path, which takes the curve
    /// sweep: each loop is swept on its own and the hole's tube taken from the outer one's, so
    /// the solid is the area between them times the path's length (Pappus: both loops are
    /// centred on the path). Until each loop was swept on its own, every loop's tube bounded a
    /// solid of its own and the hole's added its volume; `curve_sweep` takes the holes the same
    /// way.
    #[test]
    fn a_profile_s_holes_are_taken_away_round_a_closed_path() {
        let (path, length) = rounded_rectangle();
        let expected = (12.0 - 2.0) * length;
        for backwards in [false, true] {
            let profile = [rectangle(4.0, 3.0, false), rectangle(2.0, 1.0, backwards)].concat();
            let (body, _, route) = sweep_placed(&profile, &path, SweepFrame::Follow, true).unwrap();
            assert_eq!(route, SweepRoute::Curve(SweepFrame::Follow));
            let v = body.volume(1e-8).unwrap();
            assert!(
                (v - expected).abs() < 1e-4 * expected,
                "sweep_placed: {v}, not {expected}"
            );
            let (body, _) =
                curve_sweep(&profile, &path, SweepFrame::Follow, true, Contract::Closed).unwrap();
            let v = body.volume(1e-8).unwrap();
            assert!(
                (v - expected).abs() < 1e-4 * expected,
                "curve_sweep: {v}, not {expected}"
            );
        }
        // one loop is swept as before, whole
        let (body, ..) =
            sweep_placed(&rectangle(4.0, 3.0, false), &path, SweepFrame::Follow, true).unwrap();
        let v = body.volume(1e-8).unwrap();
        assert!((v - 12.0 * length).abs() < 1e-4 * 12.0 * length, "{v}");
    }

    /// A swept solid keeps the proof its result test made: `sweep_placed`'s, and `curve_sweep`'s
    /// under [`Contract::Proved`], so the next proved operation does not prove it again. Under
    /// [`Contract::Closed`] no proof is made, so none is held.
    #[test]
    fn a_proved_sweep_keeps_its_proof() {
        let (path, _) = rounded_rectangle();
        let profile = rectangle(4.0, 3.0, false);
        let (body, ..) = sweep_placed(&profile, &path, SweepFrame::Follow, true).unwrap();
        assert!(body.holds_proof(), "sweep_placed");
        let (body, _) =
            curve_sweep(&profile, &path, SweepFrame::Follow, true, Contract::Proved).unwrap();
        assert!(body.holds_proof(), "curve_sweep, proved");
        let (body, _) =
            curve_sweep(&profile, &path, SweepFrame::Follow, true, Contract::Closed).unwrap();
        assert!(!body.holds_proof(), "curve_sweep, closed");
    }

    /// The four lines of a square profile with the given half-width, in order.
    fn square(half: f64) -> Vec<Seg2> {
        let p = [
            solidcore_record::Vec2::new(-half, -half),
            solidcore_record::Vec2::new(half, -half),
            solidcore_record::Vec2::new(half, half),
            solidcore_record::Vec2::new(-half, half),
        ];
        (0..4)
            .map(|i| Seg2::Line {
                a: p[i],
                b: p[(i + 1) % 4],
            })
            .collect()
    }

    /// A profile line and arc take the plane's origin, axes and normal.
    #[test]
    fn a_profile_line_and_arc_place_on_the_plane() {
        let line = Curve::from_seg2(
            &Seg2::Line {
                a: solidcore_record::Vec2::new(0.0, 0.0),
                b: solidcore_record::Vec2::new(2.0, 0.0),
            },
            &solidcore_record::Plane::XY,
        )
        .expect("line");
        assert!(matches!(
            line,
            Curve::Line {
                start: [0.0, 0.0, 0.0],
                end: [2.0, 0.0, 0.0]
            }
        ));

        let arc = Curve::from_seg2(
            &Seg2::Arc {
                center: solidcore_record::Vec2::new(0.0, 0.0),
                radius: 1.0,
                start: 0.0,
                sweep: std::f64::consts::FRAC_PI_2,
            },
            &solidcore_record::Plane::XY,
        )
        .expect("arc");
        let Curve::Arc {
            axis, start, end, ..
        } = arc
        else {
            panic!("arc");
        };
        assert_eq!(axis, [0.0, 0.0, 1.0]);
        assert!((end - start - std::f64::consts::FRAC_PI_2).abs() < 1.0e-12);
    }

    /// Cubic, conic and higher Bézier segments become NURBS curves.
    #[test]
    fn curved_profile_segments_become_nurbs() {
        let v = |x, y| solidcore_record::Vec2::new(x, y);
        let cubic = Curve::from_seg2(
            &Seg2::Cubic {
                p0: v(0.0, 0.0),
                p1: v(1.0, 0.0),
                p2: v(1.0, 1.0),
                p3: v(0.0, 1.0),
            },
            &solidcore_record::Plane::XY,
        )
        .expect("cubic");
        let Curve::Nurbs {
            degree,
            points,
            knots,
        } = cubic
        else {
            panic!("cubic is a NURBS");
        };
        assert_eq!(degree, 3);
        assert_eq!(points.len(), 4);
        assert_eq!(knots, [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(points[1], [1.0, 0.0, 0.0, 1.0]);

        let conic = Curve::from_seg2(
            &Seg2::Conic {
                a: v(0.0, 0.0),
                apex: v(1.0, 1.0),
                b: v(2.0, 0.0),
                w: 0.5,
            },
            &solidcore_record::Plane::XY,
        )
        .expect("conic");
        let Curve::Nurbs {
            degree,
            points,
            knots,
        } = conic
        else {
            panic!("conic is a NURBS");
        };
        assert_eq!(degree, 2);
        assert_eq!(points[1], [1.0, 1.0, 0.0, 0.5]);
        assert_eq!(knots, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        // At t = 1/2 the rational quadratic's Euclidean point is
        // (a + 2 w apex + b) / (2 + 2 w), with the ends at weight 1.
        let at = |index: usize| points[index][..3].to_vec();
        let weight = points[1][3];
        let mid = [
            (at(0)[0] + 2.0 * weight * at(1)[0] + at(2)[0]) / (2.0 + 2.0 * weight),
            (at(0)[1] + 2.0 * weight * at(1)[1] + at(2)[1]) / (2.0 + 2.0 * weight),
            (at(0)[2] + 2.0 * weight * at(1)[2] + at(2)[2]) / (2.0 + 2.0 * weight),
        ];
        assert!((mid[0] - 1.0).abs() < 1.0e-12);
        assert!((mid[1] - 1.0 / 3.0).abs() < 1.0e-12);

        let mut bezier_points = [v(0.0, 0.0); solidcore_record::MAX_BEZIER_CTRL];
        for (index, point) in bezier_points.iter_mut().enumerate().take(5) {
            *point = v(index as f64, 0.0);
        }
        let bezier = Curve::from_seg2(
            &Seg2::Bezier {
                n: 4,
                p: bezier_points,
            },
            &solidcore_record::Plane::XY,
        )
        .expect("bezier");
        let Curve::Nurbs {
            degree,
            points,
            knots,
        } = bezier
        else {
            panic!("bezier is a NURBS");
        };
        assert_eq!(degree, 4);
        assert_eq!(points.len(), 5);
        assert_eq!(points[4], [4.0, 0.0, 0.0, 1.0]);
        assert_eq!(knots.len(), 10);

        assert!(Curve::from_seg2(
            &Seg2::Bezier {
                n: 0,
                p: bezier_points,
            },
            &solidcore_record::Plane::XY,
        )
        .is_none());
        assert!(Curve::from_seg2(
            &Seg2::Conic {
                a: v(0.0, 0.0),
                apex: v(1.0, 1.0),
                b: v(2.0, 0.0),
                w: 0.0,
            },
            &solidcore_record::Plane::XY,
        )
        .is_none());
    }

    /// Two square profile sections loft into the expected closed box.
    #[test]
    fn two_profile_sections_loft_to_a_closed_box() {
        let lower: Vec<Curve> = square(2.0)
            .iter()
            .map(|s| Curve::from_seg2(s, &solidcore_record::Plane::XY).expect("lower"))
            .collect();
        let upper: Vec<Curve> = square(2.0)
            .iter()
            .map(|s| {
                Curve::from_seg2(
                    s,
                    &solidcore_record::Plane {
                        origin: solidcore_record::Vec3::new(0.0, 0.0, 6.0),
                        ..solidcore_record::Plane::XY
                    },
                )
                .expect("upper")
            })
            .collect();
        let body = loft(&[lower, upper], 1, true).expect("loft");
        assert_eq!(body.counts().expect("counts"), [6, 12, 8]);
        assert!((body.volume(1.0e-3).expect("volume") - 96.0).abs() < 1.0e-6);
    }

    /// A whole circle touching the revolve axis must not depend on the position of its seam.
    #[test]
    fn full_tangent_circle_revolve_is_independent_of_profile_seam() {
        let radius = 10.0;
        for (centre, reference) in [
            (-10.0, [1.0, 0.0, 0.0]),
            (10.01, [1.0, 0.0, 0.0]),
            (10.0, [-1.0, 0.0, 0.0]),
            (10.0, [1.0, 0.0, 0.0]),
            (10.0, [0.0, 0.0, 1.0]),
            (10.0000000001, [1.0, 0.0, 0.0]),
        ] {
            let circle = [Curve::Arc {
                center: [centre, 0.0, 15.91],
                axis: [0.0, -1.0, 0.0],
                reference,
                radius,
                start: 0.0,
                end: 2.0 * PI,
            }];
            let body = revolve(&circle, [0.0; 3], [0.0, 0.0, -1.0], 2.0 * PI, true).unwrap_or_else(
                |error| panic!("centre {centre}, reference {reference:?}: {error}"),
            );
            body.check_solid().unwrap_or_else(|error| {
                panic!("centre {centre}, reference {reference:?}: {error}")
            });
            assert_eq!(body.solid_count().expect("solid count"), 1);
            let volume = body.volume(1.0e-3).expect("volume");
            let expected = 2.0 * PI * PI * centre.abs() * radius * radius;
            assert!((volume - expected).abs() < 1.0e-3, "{volume} vs {expected}");
        }
    }

    /// #22655: a sweep's plain call tests its solid for closure only ([`finish_closed`],
    /// `Contract::Closed`), so it decides no volume sign. Since #21968 every extrusion and
    /// revolution SolidCraft made, a cut's tools among them, was proved valid and facing out,
    /// one decided volume sign each, and nothing read the proof. Counted on the kernel, so the
    /// same on every machine. A caller that wants the proof asks for it: `check_solid` on the
    /// same body decides one.
    #[test]
    fn a_plain_sweep_decides_no_volume_sign() {
        use crate::session::counted;
        use solidcore::kernel::WorkCounters;
        const Z: [f64; 3] = [0.0, 0.0, 1.0];
        let circle = [Curve::Arc {
            center: [0.0, 0.0, 0.0],
            axis: Z,
            reference: [1.0, 0.0, 0.0],
            radius: 3.0,
            start: 0.0,
            end: 2.0 * PI,
        }];
        let (cylinder, decided) = counted(WorkCounters::volume_sign_decisions, || {
            extrude(&circle, Z, 2.0, 0.0, DraftCorner::default(), true)
        });
        let cylinder = cylinder.expect("extrude");
        assert_eq!(decided, 0, "the extrusion");
        // x 10 to 20, z 0 to 30 in the XZ plane, turned 270 degrees about Z
        let p = [[10.0, 0.0], [20.0, 0.0], [20.0, 30.0], [10.0, 30.0]];
        let rectangle: Vec<Curve> = (0..4)
            .map(|i| Curve::Line {
                start: [p[i][0], 0.0, p[i][1]],
                end: [p[(i + 1) % 4][0], 0.0, p[(i + 1) % 4][1]],
            })
            .collect();
        let (ring, decided) = counted(WorkCounters::volume_sign_decisions, || {
            revolve(&rectangle, [0.0; 3], Z, 1.5 * PI, true)
        });
        ring.expect("revolve");
        assert_eq!(decided, 0, "the revolution");
        let (checked, decided) = counted(WorkCounters::volume_sign_decisions, || {
            cylinder.check_solid()
        });
        assert_eq!(checked, Ok(()));
        assert_eq!(decided, 1, "the proof asked for");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
