
    use super::*;

    fn def(start: f64, end: f64) -> ArcDefinition {
        ArcDefinition {
            centre: Point3::new(1.0, 2.0, 3.0),
            axis: Vec3::new(0.0, 0.0, 2.0),
            reference: Vec3::new(3.0, 0.0, 0.0),
            radius: 2.0,
            start,
            end,
        }
    }

    fn near(p: Point3, q: Point3) -> bool {
        (p - q).length() < 1e-12
    }

    fn pieces(k: &Kernel, defs: &[ArcDefinition]) -> Vec<PathPiece> {
        defs.iter()
            .map(|a| PathPiece::of_arc(k, a).unwrap())
            .collect()
    }

    /// An arc from its centre, axis, start and end direction: a quarter, three quarters the
    /// other way round, and a full turn back to the start's direction; refused on the axis.
    #[test]
    fn an_arc_from_points_sweeps_anticlockwise_to_the_end_direction() {
        let k = Kernel::default();
        let c = Point3::new(1.0, 2.0, 3.0);
        let up = Vec3::new(0.0, 0.0, 5.0);
        // From +X (radius 4) to the +Y direction (at any distance and height): a quarter turn.
        let quarter = ArcDefinition::from_points(
            c,
            up,
            c + Vec3::new(4.0, 0.0, 1.0),
            c + Vec3::new(0.0, 9.0, -2.0),
        )
        .unwrap();
        assert!(
            (quarter.radius - 4.0).abs() < 1e-12 && (quarter.sweep() - 0.5 * PI).abs() < 1e-12,
            "{quarter:?}"
        );
        let ends = Ellipse::arc(&k, &quarter).unwrap().base().ends().unwrap();
        assert!(
            near(ends.start, c + Vec3::new(4.0, 0.0, 0.0))
                && near(ends.end, c + Vec3::new(0.0, 4.0, 0.0)),
            "{ends:?}"
        );
        // About -Z the same points are three quarters round.
        let three = ArcDefinition::from_points(
            c,
            up * -1.0,
            c + Vec3::new(4.0, 0.0, 0.0),
            c + Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        assert!((three.sweep() - 1.5 * PI).abs() < 1e-12, "{three:?}");
        // The end in the start's direction: a full turn.
        let full = ArcDefinition::from_points(
            c,
            up,
            c + Vec3::new(4.0, 0.0, 0.0),
            c + Vec3::new(2.0, 0.0, 0.0),
        )
        .unwrap();
        assert!((full.sweep() - TAU).abs() < 1e-12, "{full:?}");
        assert!(ArcDefinition::from_points(
            c,
            up,
            c + Vec3::new(0.0, 0.0, 3.0),
            c + Vec3::new(1.0, 0.0, 0.0)
        )
        .is_err());
        assert!(ArcDefinition::from_points(c, up, c + Vec3::new(1.0, 0.0, 0.0), c).is_err());
        assert!(
            ArcDefinition::from_points(c, Vec3::new(0.0, 0.0, 0.0), c + Vec3::X, c + Vec3::Y)
                .is_err()
        );
    }

    #[test]
    fn an_arc_starts_and_ends_at_its_angles_on_its_circle() {
        let k = Kernel::default();
        let a = def(0.5 * PI, PI);
        let e = Ellipse::arc(&k, &a).unwrap();
        let ends = e.base().ends().unwrap();
        // The centre plus r (cos t, sin t, 0).
        assert!(near(ends.start, Point3::new(1.0, 4.0, 3.0)));
        assert!(near(ends.end, Point3::new(-1.0, 2.0, 3.0)));
        let iv = e.base().natural_interval();
        for i in 0..=8 {
            let t = iv.min() + (iv.max() - iv.min()) * f64::from(i) / 8.0;
            let p = e.base().evaluate_point(t).unwrap();
            assert!(((p - a.centre).length() - 2.0).abs() < 1e-12);
            assert!((p.z - 3.0).abs() < 1e-12);
            let angle = a.angle_of(p).unwrap();
            assert!((0.5 * PI - 1e-12..=PI + 1e-12).contains(&angle));
        }
        assert!(e.is_circle_class());
        assert!(near(
            a.point_at(0.75 * PI).unwrap(),
            Point3::new(1.0 - 2.0_f64.sqrt(), 2.0 + 2.0_f64.sqrt(), 3.0)
        ));
    }

    #[test]
    fn a_reference_off_square_is_projected_into_the_plane_of_the_axis() {
        // Accepted (1 - cos within SQUARE_TOL), but the circle lies in the plane square to
        // the axis, not tilted by the reference's axial component (5e-7 at this radius
        // without the projection).
        let k = Kernel::default();
        let a = ArcDefinition {
            centre: Point3::ZERO,
            axis: Vec3::Z,
            reference: Vec3::new(1.0, 0.0, 5e-10),
            radius: 1000.0,
            start: 0.3,
            end: 0.3 + TAU,
        };
        let e = Ellipse::arc(&k, &a).unwrap();
        let iv = e.base().natural_interval();
        for i in 0..=16 {
            let t = iv.min() + (iv.max() - iv.min()) * f64::from(i) / 16.0;
            let p = e.base().evaluate_point(t).unwrap();
            assert!(p.z.abs() < 1e-12, "{p:?}");
            assert!(a.point_at(t).unwrap().z.abs() < 1e-12);
        }
    }

    #[test]
    fn a_point_s_bound_covers_its_rounding() {
        let a = def(0.0, 1.0);
        let (p, bound) = a.point_at_bounded(1.0, 0.0).unwrap();
        let q = Point3::new(
            1.0 + 2.0 * det::cos(1.0_f64),
            2.0 + 2.0 * det::sin(1.0_f64),
            3.0,
        );
        assert!((p - q).length() <= bound && bound < 1e-12);
        // An angle given within 1e-6: the bound grows by r 1e-6.
        let (_, wide) = a.point_at_bounded(1.0, 1e-6).unwrap();
        assert!(wide >= 2e-6);
    }

    #[test]
    fn an_angle_just_below_a_whole_turn_is_in_range() {
        let a = ArcDefinition {
            centre: Point3::ZERO,
            ..def(0.0, 1.0)
        };
        // atan2 gives -1e-20, which rounds to 2 pi when moved up a turn.
        let p = Point3::new(1.0, -1e-20, 0.0);
        let t = a.angle_of(p).unwrap();
        assert!((0.0..TAU).contains(&t), "{t}");
    }

    #[test]
    fn a_full_turn_closes() {
        let k = Kernel::default();
        let e = Ellipse::arc(&k, &def(1.0, 1.0 + TAU)).unwrap();
        let ends = e.base().ends().unwrap();
        assert!(near(ends.start, ends.end));
        assert!(near(ends.start, def(0.0, 1.0).point_at(1.0).unwrap()));
    }

    /// The curve of `a`: its ends, whether it is closed, and the farthest any of 64
    /// points along it is off the circle (relative to the radius).
    fn shape(k: &Kernel, a: &ArcDefinition) -> (Point3, Point3, bool, f64) {
        let e = Ellipse::arc(k, a).unwrap();
        let ends = e.base().ends().unwrap();
        let iv = e.base().natural_interval();
        let closed = crate::curve::curve::p4::is_closed_base(k, e.base(), &iv, 0.0).unwrap();
        // The angular domain agrees: a full turn when closed, else the sweep.
        let degrees = e.step_interval();
        let sweep = if closed {
            360.0
        } else {
            a.sweep() * 180.0 / PI
        };
        assert!(
            degrees.min() == 0.0 && (degrees.max() - sweep).abs() <= 1e-12 * 360.0,
            "{degrees:?} for a sweep of {sweep} degrees"
        );
        let normal = a.placement().unwrap().z_axis();
        let off = (0..=64)
            .map(|i| {
                let t = iv.min() + (iv.max() - iv.min()) * f64::from(i) / 64.0;
                let d = e.base().evaluate_point(t).unwrap() - a.centre;
                let along = d.dot(normal);
                let across = (d - normal * along).length();
                (across - a.radius).abs().max(along.abs()) / a.radius
            })
            .fold(0.0, f64::max);
        (ends.start, ends.end, closed, off)
    }

    /// solidcore#3442: an arc short of a full turn by more than the angular tolerance
    /// at its radius (zone tolerance 1e-5 over the radius) stays open, its end at its
    /// end angle and every point on its circle; by less, or by nothing, it is the
    /// closed circle. At radius 100 the tolerance is 1e-7 rad, at radius 2 it is 5e-6.
    #[test]
    fn an_arc_closes_only_at_a_full_turn_within_the_angular_tolerance() {
        let k = Kernel::default();
        let on = |p: Point3, q: Point3, r: f64| (p - q).length() <= 1e-12 * r;
        let at = |radius: f64, short: f64| ArcDefinition {
            // The frame of the first arc in the issue (axis and reference not unit).
            centre: Point3::new(-46.642538064907995, -99.52832980274029, 196.23709207988531),
            axis: Vec3::new(-0.560750111753277, -0.9210425121131868, 1.0595970762771103),
            reference: Vec3::new(
                -0.45267220923568924,
                -1.069287548824933,
                -1.1690248206513878,
            ),
            radius,
            start: 0.7,
            end: 0.7 + TAU - short,
        };
        for (radius, short, closes) in [
            (100.0, 1e-3, false),
            (100.0, 1e-6, false),
            (100.0, 0.0, true),
            (2.0, 1e-3, false),
            (2.0, 1e-6, true),
            (2.0, 0.0, true),
        ] {
            let a = at(radius, short);
            let (start, end, closed, off) = shape(&k, &a);
            let case = format!("radius {radius}, short by {short}");
            assert_eq!(closed, closes, "{case}");
            assert!(
                off <= 1e-13,
                "{case}: a point off the circle by {off} of the radius"
            );
            assert!(
                on(start, a.point_at(a.start).unwrap(), radius),
                "{case}: {start:?}"
            );
            if closes {
                assert_eq!(start, end, "{case}");
            } else {
                assert!(
                    on(end, a.point_at(a.end).unwrap(), radius),
                    "{case}: {end:?}"
                );
                let gap = (end - start).length();
                assert!(gap > 0.5 * radius * short, "{case}: ends {gap} apart");
            }
        }
    }

    #[test]
    fn bad_definitions_are_refused() {
        let k = Kernel::default();
        let bad = [
            ArcDefinition {
                axis: Vec3::ZERO,
                ..def(0.0, 1.0)
            },
            ArcDefinition {
                reference: Vec3::new(1.0, 0.0, 1e-6),
                ..def(0.0, 1.0)
            },
            ArcDefinition {
                axis: Vec3::new(f64::NAN, 0.0, 1.0),
                ..def(0.0, 1.0)
            },
            ArcDefinition {
                radius: 0.0,
                ..def(0.0, 1.0)
            },
            def(1.0, 1.0),
            def(0.0, TAU + 1e-6),
            def(0.0, f64::NAN),
        ];
        for a in bad {
            assert!(
                matches!(Ellipse::arc(&k, &a), Err(SolidError::InvalidInput { .. })),
                "{a:?}"
            );
        }
        // No axis: no point and no angle either (no fallback to the given axis).
        let none = ArcDefinition {
            axis: Vec3::ZERO,
            ..def(0.0, 1.0)
        };
        assert!(none.point_at(0.5).is_err());
        assert!(none.angle_of(Point3::ZERO).is_err());
    }

    #[test]
    fn pieces_of_one_circle_lie_on_it_and_share_its_frame() {
        let tol = 1e-6;
        let one = arcs_on_one_circle(&def(0.0, 1.0), &def(1.0, 2.0), tol).unwrap();
        assert_eq!(one.circle, Verdict::Yes);
        assert_eq!(one.frame, Verdict::Yes);
        // Another reference: the same circle, another frame.
        let turned = ArcDefinition {
            reference: Vec3::new(0.0, 1.0, 0.0),
            ..def(0.0, 1.0)
        };
        let other = arcs_on_one_circle(&def(0.0, 1.0), &turned, tol).unwrap();
        assert_eq!(other.circle, Verdict::Yes);
        assert_eq!(other.frame, Verdict::No);
    }

    #[test]
    fn a_moved_arc_is_on_another_circle() {
        let tol = 1e-6;
        let a = def(0.0, 1.0);
        let moved = |d: Vec3| ArcDefinition {
            centre: a.centre + d,
            ..a
        };
        let far = arcs_on_one_circle(&a, &moved(Vec3::new(2e-6, 0.0, 0.0)), tol).unwrap();
        assert_eq!(far.circle, Verdict::No);
        // A centre exactly the tolerance away is not decided.
        let edge = ArcDefinition {
            centre: Point3::ZERO,
            ..a
        };
        let at = ArcDefinition {
            centre: Point3::new(tol, 0.0, 0.0),
            ..a
        };
        assert_eq!(
            arcs_on_one_circle(&edge, &at, tol).unwrap().circle,
            Verdict::Undecided
        );
        let bigger = ArcDefinition {
            radius: 2.0 + 2e-6,
            ..a
        };
        assert_eq!(
            arcs_on_one_circle(&a, &bigger, tol).unwrap().circle,
            Verdict::No
        );
        let reversed = ArcDefinition {
            axis: Vec3::new(0.0, 0.0, -1.0),
            ..a
        };
        assert_eq!(
            arcs_on_one_circle(&a, &reversed, tol).unwrap().circle,
            Verdict::No
        );
        // Tilted by 1e-6 radians: 2e-6 at the rim.
        let tilted = ArcDefinition {
            axis: Vec3::new(1e-6, 0.0, 1.0),
            reference: Vec3::new(1.0, 0.0, -1e-6),
            ..a
        };
        assert_eq!(
            arcs_on_one_circle(&a, &tilted, tol).unwrap().circle,
            Verdict::No
        );
    }

    #[test]
    fn the_tilt_is_measured_by_the_rim_s_move() {
        // Axes 60 degrees apart, radius 1: the rim moves 2 sin 30 = 1, more than the
        // 0.9 allowed, though R sin 60 = 0.87 is not.
        let a = ArcDefinition {
            centre: Point3::ZERO,
            axis: Vec3::Z,
            reference: Vec3::X,
            radius: 1.0,
            start: 0.0,
            end: 1.0,
        };
        let (s, c) = det::sin_cos(PI / 3.0);
        let b = ArcDefinition {
            axis: Vec3::new(0.0, s, c),
            ..a
        };
        assert_eq!(arcs_on_one_circle(&a, &b, 0.9).unwrap().circle, Verdict::No);
        assert_eq!(
            arcs_on_one_circle(&a, &b, 1.1).unwrap().circle,
            Verdict::Yes
        );
    }

    #[test]
    fn an_open_run_joins_into_one_arc() {
        let k = Kernel::default();
        let run = pieces(&k, &[def(0.25, 1.0), def(1.0, 2.5)]);
        let (joined, e) = join_arcs(&k, &run, Join::Open, 1e-6).unwrap();
        assert!((joined.start - 0.25).abs() < 1e-12);
        assert!((joined.sweep() - 2.25).abs() < 1e-12);
        let ends = e.base().ends().unwrap();
        assert!(near(ends.start, def(0.0, 1.0).point_at(0.25).unwrap()));
        assert!(near(ends.end, def(0.0, 1.0).point_at(2.5).unwrap()));
    }

    /// #29629: two arcs of nearly one circle (centres 6.4e-6 apart, radii 0.5 and 0.5000059,
    /// from an imported drawing) join into an arc from the first's start to the second's end,
    /// to rounding, both proved on its circle to the tolerance. On the first's circle, the
    /// arc ended 5.7e-6 from the second's end, where the next curve of the profile starts.
    #[test]
    fn an_open_run_of_nearly_one_circle_joins_end_to_end() {
        let k = Kernel::default();
        // As drawn, and moved 1e6 mm along x, where the rounding is a million times larger
        // but still far under the 5.7e-6 gap.
        for shift in [0.0, 1e6] {
            let arc = |c: [f64; 2], radius: f64, from: f64, to: f64| ArcDefinition {
                centre: Point3::new(c[0] + shift, c[1], 0.0),
                axis: Vec3::new(0.0, 0.0, 1.0),
                reference: Vec3::new(1.0, 0.0, 0.0),
                radius,
                start: from.to_radians(),
                end: to.to_radians(),
            };
            let a = arc(
                [-5.930429996274423, -22.47064000154307],
                0.4999999868724225,
                314.9999998231548,
                359.99999896937163,
            );
            let b = arc(
                [-5.930435892062919, -22.470642463827772],
                0.5000058826669371,
                0.00028112310683724997,
                52.775691578052836,
            );
            let tol = 1e-5;
            let run = pieces(&k, &[a, b]);
            let (joined, e) = join_arcs(&k, &run, Join::Open, tol).unwrap();
            let ends = e.base().ends().unwrap();
            let (s, z) = (a.point_at(a.start).unwrap(), b.point_at(b.end).unwrap());
            let close = 1e-13 * (1.0 + shift);
            assert!(
                (ends.start - s).length() < close,
                "{shift}: {:?} {s:?}",
                ends.start
            );
            assert!(
                (ends.end - z).length() < close,
                "{shift}: {:?} {z:?}",
                ends.end
            );
            for piece in [a, b] {
                assert!(arcs_on_one_circle(&joined, &piece, tol)
                    .unwrap()
                    .circle
                    .is_yes());
            }
            assert!((joined.sweep() - (b.end + TAU - a.start)).abs() < 1e-5);
        }
    }

    #[test]
    fn a_closed_run_is_the_full_circle_with_its_seam_where_asked() {
        let k = Kernel::default();
        let run = pieces(&k, &[def(0.0, 1.0), def(1.0, 2.5), def(2.5, TAU)]);
        let (at_zero, _) = join_arcs(&k, &run, Join::ClosedAtFrameStart, 1e-6).unwrap();
        assert_eq!((at_zero.start, at_zero.end), (0.0, TAU));
        let (mid, e) = join_arcs(&k, &run, Join::ClosedAtMiddleOfLongest, 1e-6).unwrap();
        // The longest is 2.5 .. 2 pi: its middle.
        let seam = 0.5 * (2.5 + TAU);
        assert!((mid.start - seam).abs() < 1e-12);
        let ends = e.base().ends().unwrap();
        assert!(near(ends.start, ends.end));
        assert!(near(ends.start, def(0.0, 1.0).point_at(seam).unwrap()));
    }

    #[test]
    fn equal_pieces_put_the_seam_in_the_first() {
        // Four quarters, the third longer by a few ulps (as computed angles give): equal
        // within the tolerance, so the seam stays in the first, whatever the rounding.
        let k = Kernel::default();
        let q = 0.5 * PI;
        let ends = [0.0, q, 2.0 * q, 3.0 * q + 4e-15, TAU];
        let defs: Vec<ArcDefinition> = ends.windows(2).map(|w| def(w[0], w[1])).collect();
        let run = pieces(&k, &defs);
        let (mid, _) = join_arcs(&k, &run, Join::ClosedAtMiddleOfLongest, 1e-6).unwrap();
        assert_eq!(mid.start, 0.5 * q);
        // One longer at the rim than the tolerance: its middle.
        let ends = [0.0, q, 2.0 * q, 3.0 * q + 1e-3, TAU];
        let defs: Vec<ArcDefinition> = ends.windows(2).map(|w| def(w[0], w[1])).collect();
        let run = pieces(&k, &defs);
        let (mid, _) = join_arcs(&k, &run, Join::ClosedAtMiddleOfLongest, 1e-6).unwrap();
        assert!((mid.start - (2.0 * q + 0.5 * (q + 1e-3))).abs() < 1e-15);
    }

    #[test]
    fn a_run_off_one_circle_or_apart_is_refused() {
        let k = Kernel::default();
        let moved = ArcDefinition {
            centre: Point3::new(1.0, 2.0, 3.1),
            ..def(1.0, 2.0)
        };
        let gap = def(1.1, 2.0);
        for second in [moved, gap] {
            let run = pieces(&k, &[def(0.0, 1.0), second]);
            assert!(matches!(
                join_arcs(&k, &run, Join::Open, 1e-6),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert!(join_arcs(&k, &[], Join::Open, 1e-6).is_err());
        // A piece that is a curve, not an arc's definition.
        let arc = Curve::from(Ellipse::arc(&k, &def(1.0, 2.0)).unwrap());
        let run = [
            PathPiece::of_arc(&k, &def(0.0, 1.0)).unwrap(),
            PathPiece::of_curve(arc),
        ];
        assert!(join_arcs(&k, &run, Join::Open, 1e-6).is_err());
    }

    #[test]
    fn a_run_drifting_piece_by_piece_is_refused() {
        // Each centre 0.9e-6 from the one before, tol 1e-6: consecutive pieces agree, but
        // the sixth is 4.5e-6 off the first's circle.
        let k = Kernel::default();
        let defs: Vec<ArcDefinition> = (0..6)
            .map(|i| ArcDefinition {
                centre: Point3::new(0.9e-6 * f64::from(i), 0.0, 0.0),
                axis: Vec3::Z,
                reference: Vec3::X,
                radius: 1.0,
                start: f64::from(i) * 0.5,
                end: f64::from(i + 1) * 0.5,
            })
            .collect();
        let run = pieces(&k, &defs);
        assert!(matches!(
            join_arcs(&k, &run, Join::Open, 1e-6),
            Err(SolidError::InvalidInput { .. })
        ));
        // The first two alone are within the tolerance.
        assert!(join_arcs(&k, &run[..2], Join::Open, 1e-6).is_ok());
    }

    #[test]
    fn a_closed_run_of_two_turns_is_refused() {
        // Four half arcs meet end to end round the run, but turn twice.
        let k = Kernel::default();
        let defs = [
            def(0.0, PI),
            def(PI, TAU),
            def(TAU, 3.0 * PI),
            def(3.0 * PI, 2.0 * TAU),
        ];
        let run = pieces(&k, &defs);
        for join in [Join::ClosedAtFrameStart, Join::ClosedAtMiddleOfLongest] {
            assert!(matches!(
                join_arcs(&k, &run, join, 1e-6),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        // Two halves turn once.
        assert!(join_arcs(&k, &run[..2], Join::ClosedAtFrameStart, 1e-6).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
