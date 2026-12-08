
    use super::{Rigid2, Uncertainty};
    use crate::develop::DevelopFailure;
    use crate::eval::Curve2;
    use crate::math::{Point2, Vec2};
    use crate::prism::profile::{Loop2, Region2, Seg2, MAX_BEZIER_CTRL};
    use std::f64::consts::FRAC_1_SQRT_2;

    /// Relative agreement of two points: `|a - b| <= 1e-12 * max(1, scale)`.
    fn near(a: Point2, b: Point2, scale: f64) -> bool {
        (a - b).length() <= 1e-12 * scale.max(1.0)
    }

    /// The motion of the tests: a turn of 0.7 rad then a shift of (3, -2).
    fn motion() -> Rigid2 {
        Rigid2::turn(0.7).then(&Rigid2::shifted(Vec2::new(3.0, -2.0)))
    }

    /// The refusal of a call that must refuse with a development failure.
    fn refusal<T: std::fmt::Debug>(r: crate::Result<T>) -> DevelopFailure {
        match r {
            Ok(v) => panic!("not refused: {v:?}"),
            Err(e) => *e
                .develop_failure()
                .unwrap_or_else(|| panic!("not a development refusal: {e:?}")),
        }
    }

    const SAMPLES: [Point2; 3] = [
        Vec2 { x: 0.0, y: 0.0 },
        Vec2 { x: 1.0, y: 2.0 },
        Vec2 { x: -40.0, y: 7.0 },
    ];

    #[test]
    fn onto_lays_an_edge_on_its_target() {
        let from = [Vec2::new(1.0, 2.0), Vec2::new(3.0, 2.0)];
        let to = [Vec2::new(5.0, -3.0), Vec2::new(5.0, -1.0)];
        let m = Rigid2::onto(from, to, 0.0).unwrap();
        assert_eq!(m.cos(), 0.0);
        assert_eq!(m.sin(), 1.0);
        assert_eq!(m.point(from[0]), to[0]);
        assert_eq!(m.point(from[1]), to[1]);
        assert_eq!(m.shift(), Vec2::new(7.0, -4.0));
    }

    #[test]
    fn onto_refuses_edges_whose_lengths_differ() {
        let from = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)];
        let to = [Vec2::new(0.0, 0.0), Vec2::new(0.0, 2.0)];
        match refusal(Rigid2::onto(from, to, 0.0)) {
            DevelopFailure::EdgesDiffer {
                from: lf,
                to: lt,
                allowed,
            } => {
                assert_eq!((lf, lt), (1.0, 2.0));
                assert!(allowed > 0.0 && allowed < 1e-12, "{allowed}");
            }
            other => panic!("not EdgesDiffer: {other:?}"),
        }
        // The images' own bounds, stated by the caller, widen what is allowed.
        assert!(Rigid2::onto(from, to, 1.5).is_ok());
    }

    #[test]
    fn onto_allows_the_rounding_of_the_ends() {
        // The same 0.3-long edge, its ends rounded at 1000: the target's far end two ulps of
        // 1000.3 further, so the lengths differ in the last bits of the ends' coordinates (about
        // 2.3e-13), not of the lengths (whose own rounding is about 1e-16).
        let from = [Vec2::new(1000.0, 0.0), Vec2::new(1000.3, 0.0)];
        let to = [
            Vec2::new(0.0, 1000.0),
            Vec2::new(0.0, f64::from_bits(1000.3_f64.to_bits() + 2)),
        ];
        let (lf, lt) = ((from[1] - from[0]).length(), (to[1] - to[0]).length());
        assert_ne!(lf, lt, "the fixture's lengths differ by rounding");
        let m = Rigid2::onto(from, to, 0.0).unwrap();
        assert!(near(m.point(from[1]), to[1], 1000.0));
    }

    #[test]
    fn onto_refuses_an_edge_with_no_length_and_numbers_not_finite() {
        let p = Vec2::new(1.0, 1.0);
        let edge = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)];
        assert_eq!(
            refusal(Rigid2::onto([p, p], edge, 0.0)),
            DevelopFailure::EdgeNoLength
        );
        assert_eq!(
            refusal(Rigid2::onto(edge, [p, p], 0.0)),
            DevelopFailure::EdgeNoLength
        );
        let nan = Vec2::new(f64::NAN, 0.0);
        assert_eq!(
            refusal(Rigid2::onto([nan, p], edge, 0.0)),
            DevelopFailure::NotFinite
        );
        assert_eq!(
            refusal(Rigid2::onto(edge, edge, f64::NAN)),
            DevelopFailure::NotFinite
        );
        assert_eq!(
            refusal(Rigid2::onto(edge, edge, -1.0)),
            DevelopFailure::NotFinite
        );
        // Ends that are finite but an edge whose length overflows: refused, never a NaN turn.
        let huge = [Vec2::new(-1e308, 0.0), Vec2::new(1e308, 0.0)];
        assert_eq!(
            refusal(Rigid2::onto(huge, edge, 0.0)),
            DevelopFailure::NotFinite
        );
        assert_eq!(
            refusal(Rigid2::onto(huge, huge, 0.0)),
            DevelopFailure::NotFinite
        );
    }

    #[test]
    fn a_shift_and_a_turn_are_their_parts() {
        let s = Rigid2::shifted(Vec2::new(3.0, -2.0));
        assert_eq!(
            (s.cos(), s.sin(), s.shift()),
            (1.0, 0.0, Vec2::new(3.0, -2.0))
        );
        let t = Rigid2::turn(0.7);
        assert_eq!(t.shift(), Vec2::ZERO);
        assert!((t.angle() - 0.7).abs() <= 1e-15);
    }

    #[test]
    fn a_motion_then_its_inverse_moves_nothing() {
        let m = motion();
        for p in SAMPLES {
            assert!(near(m.then(&m.inverse()).point(p), p, p.length()));
            assert!(near(m.inverse().point(m.point(p)), p, p.length()));
        }
    }

    #[test]
    fn then_is_the_motions_in_turn() {
        let a = Rigid2::turn(0.3).then(&Rigid2::shifted(Vec2::new(1.0, 0.0)));
        let b = Rigid2::turn(-1.1).then(&Rigid2::shifted(Vec2::new(0.0, 2.0)));
        for p in SAMPLES {
            assert!(near(a.then(&b).point(p), b.point(a.point(p)), p.length()));
        }
    }

    #[test]
    fn a_motion_keeps_lengths() {
        let m = motion();
        let p = Vec2::new(1.0, 2.0);
        let q = Vec2::new(-40.0, 7.0);
        let before = (p - q).length();
        let after = (m.point(p) - m.point(q)).length();
        assert!((after - before).abs() <= 1e-12 * before);
    }

    #[test]
    fn an_arc_moved_keeps_its_radius_and_sweep() {
        let m = motion();
        let arc = Seg2::Arc {
            center: Vec2::new(1.0, 0.0),
            radius: 2.0,
            start: 0.3,
            sweep: 1.0,
        };
        let moved = m.seg(&arc);
        let Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        } = moved
        else {
            panic!("an arc moves to an arc");
        };
        assert_eq!(radius, 2.0);
        assert_eq!(sweep, 1.0);
        assert!(near(center, m.point(Vec2::new(1.0, 0.0)), 1.0));
        assert!((start - (0.3 + 0.7)).abs() <= 1e-12);
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let expect = m.point(arc.point_at(t));
            assert!(near(moved.point_at(t), expect, expect.length()));
        }
    }

    #[test]
    fn every_segment_kind_moves_as_its_points() {
        let m = motion();
        let mut bez_p = [Vec2::ZERO; MAX_BEZIER_CTRL];
        let pts = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 2.0),
            Vec2::new(3.0, 2.0),
            Vec2::new(4.0, 0.0),
        ];
        for (slot, p) in bez_p.iter_mut().zip(pts) {
            *slot = p;
        }
        let segs = [
            Seg2::Line {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(2.0, 1.0),
            },
            Seg2::Cubic {
                p0: pts[0],
                p1: pts[1],
                p2: pts[2],
                p3: pts[3],
            },
            Seg2::Conic {
                a: Vec2::new(1.0, 0.0),
                apex: Vec2::new(1.0, 1.0),
                b: Vec2::new(0.0, 1.0),
                w: FRAC_1_SQRT_2,
            },
            Seg2::Bezier { n: 3, p: bez_p },
        ];
        for s in &segs {
            let moved = m.seg(s);
            for i in 0..=8 {
                let t = f64::from(i) / 8.0;
                let expect = m.point(s.point_at(t));
                assert!(near(moved.point_at(t), expect, expect.length()));
            }
        }
        let Seg2::Bezier { p, .. } = m.seg(&segs[3]) else {
            panic!("a Bézier moves to a Bézier");
        };
        for (moved, src) in p.iter().zip(bez_p.iter()).skip(4) {
            assert_eq!(moved, src, "the unused tail stays as it was");
        }
    }

    #[test]
    fn a_region_moves_loop_by_loop() {
        let m = motion();
        let square = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let c = [
                Vec2::new(x0, y0),
                Vec2::new(x1, y0),
                Vec2::new(x1, y1),
                Vec2::new(x0, y1),
            ];
            Loop2 {
                segs: (0..4)
                    .map(|i| Seg2::Line {
                        a: c[i],
                        b: c[(i + 1) % 4],
                    })
                    .collect(),
            }
        };
        let region = Region2 {
            outer: square(0.0, 0.0, 4.0, 4.0),
            holes: vec![square(1.0, 1.0, 2.0, 2.0)],
        };
        let moved = m.region(&region);
        assert_eq!(moved.holes.len(), 1);
        for (out, src) in moved.loops().zip(region.loops()) {
            assert_eq!(out.segs.len(), src.segs.len());
            for (o, s) in out.segs.iter().zip(&src.segs) {
                assert_eq!(*o, m.seg(s));
            }
        }
    }

    #[test]
    fn a_rational_pcurve_moves_by_its_weighted_controls() {
        let m = motion();
        let h = FRAC_1_SQRT_2;
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let rational = Curve2::RationalSpline {
            knots: knots.clone(),
            homogeneous: vec![[1.0, 0.0, 1.0], [h, h, h], [0.0, 1.0, 1.0]],
        };
        let polynomial = Curve2::Spline {
            knots,
            points: vec![[1.0, 0.0], [h, h], [0.0, 1.0]],
        };
        for c in [rational, polynomial] {
            let moved = m.curve2(&c);
            for i in 0..=8 {
                let t = f64::from(i) / 8.0;
                let src = c.eval(t).expect("inside the interval");
                let got = moved.eval(t).expect("inside the interval");
                let expect = m.point(Vec2::new(src[0], src[1]));
                assert!(near(Vec2::new(got[0], got[1]), expect, expect.length()));
            }
        }
    }

    /// A face laid where its edge is longer than its partner's by the two bounds lies within the
    /// uncertainty at the far end, which the per-end allowance alone did not cover.
    #[test]
    fn a_laid_face_is_within_its_uncertainty_where_its_lengths_differ() {
        let to = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)];
        let to_bounds = [5e-7, 1e-12];
        let from = [Vec2::new(5.0, 5.0), Vec2::new(5.0, 15.0 + 1e-6)];
        let from_bounds = [5e-7, 1e-12];
        let m = Rigid2::onto(from, to, 1e-6 + 2e-12).unwrap();
        let u = Uncertainty::NONE
            .laid(from, from_bounds, to, to_bounds)
            .unwrap();
        let gap = (m.point(from[1]) - to[1]).length();
        assert!(gap <= to_bounds[1] + from_bounds[1] + u.at(to[1]), "{gap}");
        assert!(gap > to_bounds[1] + from_bounds[1], "{gap}");
    }

    /// The bound grows with the distance from its anchor; a zero-length edge cannot be laid.
    #[test]
    fn an_uncertainty_grows_with_its_lever() {
        let u = Uncertainty {
            anchor: Vec2::ZERO,
            offset: 1e-9,
            lever: 1e-6,
        };
        assert!((u.at(Vec2::new(3.0, 4.0)) - (1e-9 + 5e-6)).abs() <= 1e-20);
        assert!(u.at(Vec2::ZERO) >= 1e-9);
        let one = [Vec2::new(1.0, 1.0); 2];
        let to = [Vec2::ZERO, Vec2::new(1.0, 0.0)];
        assert_eq!(
            Uncertainty::NONE
                .laid(one, [0.0; 2], to, [0.0; 2])
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::EdgeNoLength)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
