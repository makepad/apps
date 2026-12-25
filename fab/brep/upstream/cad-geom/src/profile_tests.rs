
    use super::*;

    #[test]
    fn text_curvature_corners_have_a_certified_height_bound() {
        // Our own narrow arch, monotone in x: at t=1/2, v=(0.015,0)
        // and a=(-0.06,-72), so R=0.015²/72=0.000003125.
        // Its box diagonal is >=12, hence the kernel minimum is >=0.0012.
        let points = [
            Vec2::ZERO,
            Vec2::new(12.0, 12.0),
            Vec2::new(0.02, 12.0),
            Vec2::new(12.0, 0.0),
        ];
        for scale in [1.0, 4.0, 16.0] {
            let p = points.map(|p| p * scale);
            let tolerance = 12.0 * scale / 500.0;
            let result = cubic_cleanup_corners(p, tolerance, 1e-4, &[], TextCorner::Pointed)
                .expect("certified corner");
            assert_eq!(result.first().unwrap().start(), p[0]);
            assert_eq!(result.last().unwrap().end(), p[3]);
            for (a, b) in result.iter().zip(result.iter().skip(1)) {
                assert_eq!(a.end(), b.start());
            }
            let lines: Vec<_> = result
                .iter()
                .filter(|s| matches!(s, Seg2::Line { .. }))
                .collect();
            assert_eq!(lines.len(), 2);
            // The two replacement segments fit in one box of diameter <=h/500.
            let a = lines[0].start();
            let corner = lines[0].end();
            let b = lines[1].end();
            assert_eq!(corner, lines[1].start());
            // The arch has exact box [0,12] x [0,9], diagonal 15.
            // Distinct shoulders must survive profile endpoint joining; the
            // radius minimum (15/10000) exceeds its 0.0001 mm join tolerance
            // at every scale in this fixture.
            assert!(a.dist(b) >= 0.0015 * scale);
            assert!(
                a.dist(b) <= tolerance
                    && a.dist(corner) <= tolerance
                    && b.dist(corner) <= tolerance
            );
            let original = Seg2::Cubic {
                p0: p[0],
                p1: p[1],
                p2: p[2],
                p3: p[3],
            };
            // Measured checks supplement the analytic, outward-rounded hull
            // certificate in the implementation; they do not make decisions.
            for i in 0..=200 {
                let q = original.point_at(f64::from(i) / 200.0);
                let distance = result
                    .iter()
                    .map(|s| q.dist(s.point_at(s.closest_param(q))))
                    .fold(f64::INFINITY, f64::min);
                assert!(distance <= tolerance);
            }
            for line in lines {
                for i in 0..=100 {
                    let q = line.point_at(f64::from(i) / 100.0);
                    assert!(q.dist(original.point_at(original.closest_param(q))) <= tolerance);
                }
            }
        }
    }

    #[test]
    fn text_curvature_cleanup_covers_both_ends_and_respects_other_contours() {
        let points = [
            Vec2::ZERO,
            Vec2::new(0.0001, 0.0),
            Vec2::new(12.0, 12.0),
            Vec2::new(12.0, 12.0001),
        ];
        let cleaned = cubic_cleanup_corners(points, 0.06, 0.0, &[], TextCorner::Pointed)
            .expect("both tight ends");
        assert_eq!(
            cleaned
                .iter()
                .filter(|s| matches!(s, Seg2::Line { .. }))
                .count(),
            4
        );
        let arch = [
            Vec2::ZERO,
            Vec2::new(12.0, 12.0),
            Vec2::new(0.02, 12.0),
            Vec2::new(12.0, 0.0),
        ];
        let nearby = vec![Seg2::Line {
            a: Vec2::new(5.9, 9.0),
            b: Vec2::new(6.1, 9.0),
        }];
        assert!(cubic_cleanup_corners(arch, 0.024, 1e-4, &[nearby], TextCorner::Pointed).is_none());
    }

    /// No piece is shorter than the distance the caller joins points at, in either form: the
    /// tight ends of the first curve lie within 1e-7 of its own ends, so its corners become
    /// chords, and the second is like a letter's top at the default 5 mm.
    #[test]
    fn text_curvature_corners_leave_no_piece_the_caller_would_join() {
        let curves = [
            [
                Vec2::ZERO,
                Vec2::new(0.0001, 0.0),
                Vec2::new(12.0, 12.0),
                Vec2::new(12.0, 12.0001),
            ],
            [
                Vec2::new(2.5, 5.1),
                Vec2::new(2.525, 5.113),
                Vec2::new(1.6, 4.78),
                Vec2::new(1.605, 4.757),
            ],
        ];
        let mut cut = 0;
        for points in curves {
            for scale in [0.5, 1.0, 2.0, 4.0] {
                for corner in [TextCorner::Pointed, TextCorner::Flat] {
                    let p = points.map(|p| p * scale);
                    let Some(pieces) = cubic_cleanup_corners(p, 0.02 * scale, 2e-4, &[], corner)
                    else {
                        continue;
                    };
                    cut += 1;
                    assert_eq!(pieces.first().map(Seg2::start), Some(p[0]));
                    assert_eq!(pieces.last().map(Seg2::end), Some(p[3]));
                    for (a, b) in pieces.iter().zip(pieces.iter().skip(1)) {
                        assert_eq!(a.end(), b.start());
                    }
                    for s in &pieces {
                        assert!(s.start().dist(s.end()) > 2e-4, "{scale} {corner:?}: {s:?}");
                    }
                }
            }
        }
        assert!(cut >= 8, "{cut}");
    }

    /// Whatever is replaced, the pieces start and end at the cubic's own ends to the last bit, so
    /// they still meet the segments beside it.
    #[test]
    fn text_curvature_cleanup_keeps_the_cubics_own_ends() {
        let mut replaced = 0;
        let mut d = 16.0_f64;
        for _ in 0..64 {
            let points = [
                Vec2::new(24.0, 32.0),
                Vec2::new(24.0, 28.0),
                Vec2::new(12.0001, d),
                Vec2::new(12.0, d),
            ];
            if let Some(pieces) =
                cubic_cleanup_corners(points, 0.024, 1e-4, &[], TextCorner::Pointed)
            {
                replaced += 1;
                assert_eq!(pieces.first().map(Seg2::start), Some(points[0]));
                assert_eq!(pieces.last().map(Seg2::end), Some(points[3]));
            }
            // The next double below.
            d = f64::from_bits(d.to_bits() - 1);
        }
        assert!(replaced > 0, "some end is tight enough to replace");
    }

    #[test]
    fn text_curvature_cleanup_keeps_ordinary_and_uncertified_cubics() {
        let arch = [
            Vec2::ZERO,
            Vec2::new(0.0, 12.0),
            Vec2::new(12.0, 12.0),
            Vec2::new(12.0, 0.0),
        ];
        assert!(
            cubic_cleanup_corners(arch, 12.0 / 500.0, 1e-4, &[], TextCorner::Pointed).is_none()
        );
        let tight = [
            Vec2::ZERO,
            Vec2::new(12.0, 12.0),
            Vec2::new(0.02, 12.0),
            Vec2::new(12.0, 0.0),
        ];
        assert!(cubic_cleanup_corners(tight, 1e-12, 1e-4, &[], TextCorner::Pointed).is_none());
        assert!(cubic_cleanup_corners(tight, f64::NAN, 1e-4, &[], TextCorner::Pointed).is_none());
        let mut invalid = tight;
        invalid[1].x = f64::INFINITY;
        assert!(cubic_cleanup_corners(invalid, 0.024, 1e-4, &[], TextCorner::Pointed).is_none());
    }

    #[test]
    fn tangent_draft_preserves_the_lower_arc_and_holes_across_the_plane() {
        use crate::tangent_draft::{contacts, fill};
        let r = 10.0;
        let angle = PI / 6.0;
        let hole = Loop2::circle(Vec2::ZERO, 2.0).reversed();
        for seam in [0.0, angle, PI, 1.5 * PI] {
            let outer = Loop2::circle_from(Vec2::ZERO, r, seam);
            let lines = contacts(&outer, Vec2::ZERO, r, angle, 1e-9);
            assert_eq!(lines.len(), 2);
            let mut section = Region2 {
                outer,
                holes: vec![hole.clone()],
            };
            fill(&mut section, &lines, 1e-9).unwrap();
            // From the equator to each contact, a circular sector of angle a
            // becomes a right triangle of area R² tan(a)/2.
            let expected = 96.0 * PI + r * r * (det::tan(angle) - angle);
            assert!((section.area() - expected).abs() < 1e-10);
            assert_eq!(section.holes.as_slice(), std::slice::from_ref(&hole));
            assert!((section.bounds().min.y + r).abs() < 1e-10);
            assert!((section.bounds().max.x - r / det::cos(angle)).abs() < 1e-10);
        }
    }

    #[test]
    fn tangent_draft_meets_the_wall_at_and_near_the_circle_seam() {
        use crate::tangent_draft::{contacts, fill};
        let center = Vec2::new(0.0, 10.0);
        let tol = 1e-9;
        // At zero draft the vertical walls meet the ends of the upper semicircle.
        // Moving the seam by 5e-10 radians leaves a 5e-9 mm piece, longer than tol.
        for seam in [PI, 0.0, PI - 5e-10, PI + 5e-10, 1.5 * PI] {
            let mut section = solid(Loop2::circle_from(center, 10.0, seam));
            let lines = contacts(&section.outer, center, 10.0, 0.0, tol);
            assert_eq!(lines.len(), 2);
            fill(&mut section, &lines, tol).unwrap();
            let edges = &section.outer.segs;
            for (a, b) in edges.iter().zip(edges.iter().cycle().skip(1)) {
                let gap = a.end().distance(b.start());
                assert!(gap <= tol, "seam {seam}, gap {gap}");
            }
            assert!((section.area() - (200.0 + 50.0 * PI)).abs() < 1e-9);
        }
    }

    #[test]
    fn tangent_draft_of_one_corner_stops_at_the_flat_base() {
        use crate::tangent_draft::{contacts, fill};
        let c = Vec2::new(4.0, 3.0);
        let outer = Loop2 {
            segs: vec![
                Seg2::Line {
                    a: Vec2::ZERO,
                    b: Vec2::new(6.0, 0.0),
                },
                Seg2::Line {
                    a: Vec2::new(6.0, 0.0),
                    b: Vec2::new(6.0, 3.0),
                },
                Seg2::Arc {
                    center: c,
                    radius: 2.0,
                    start: 0.0,
                    sweep: FRAC_PI_2,
                },
                Seg2::Line {
                    a: Vec2::new(4.0, 5.0),
                    b: Vec2::new(0.0, 5.0),
                },
                Seg2::Line {
                    a: Vec2::new(0.0, 5.0),
                    b: Vec2::ZERO,
                },
            ],
        };
        let lines = contacts(&outer, c, 2.0, PI / 4.0, 1e-9);
        assert_eq!(lines.len(), 1);
        let mut section = Region2 {
            outer,
            holes: vec![],
        };
        fill(&mut section, &lines, 1e-9).unwrap();
        let b = section.bounds();
        assert_eq!(b.min, Vec2::ZERO);
        assert!((b.max.x - (7.0 + 2.0 * 2.0_f64.sqrt())).abs() < 1e-10);
        assert_eq!(section.outer.segs.len(), 5);
    }

    fn square(x: f64, y: f64, size: f64) -> Loop2 {
        Loop2::polygon(&[
            Vec2::new(x, y),
            Vec2::new(x + size, y),
            Vec2::new(x + size, y + size),
            Vec2::new(x, y + size),
        ])
    }

    fn solid(l: Loop2) -> Region2 {
        Region2 {
            outer: l,
            holes: Vec::new(),
        }
    }

    /// A similarity undone takes each point back where it came from, turned or not.
    #[test]
    fn a_similarity_undone_gives_each_point_back() {
        for (scale, angle) in [(0.5, 0.0), (2.0, 1.0), (1e-3, -2.5)] {
            let map = Similarity2::new(scale, angle, Vec2::new(185.0, -143.5)).unwrap();
            for p in [
                Vec2::new(0.0, 0.0),
                Vec2::new(-40.0, 10.0),
                Vec2::new(1e6, -3.0),
            ] {
                let back = map.unapply(map.apply(p));
                assert!(
                    (back - p).len() <= 1e-9 * p.len().max(1.0),
                    "{scale} {angle}: {p:?} -> {back:?}"
                );
            }
        }
    }

    /// #1602: the largest circle inside a region, which bounds how far a taper can go.
    /// A line's box is its ends'; an arc's takes each quarter point it passes, whichever way it runs
    /// and wherever its angles start; a curve's follows it, not its control points.
    #[test]
    fn a_pieces_bounds_are_the_box_round_it() {
        let v = Vec2::new;
        let boxed = |seg: Seg2| {
            let b = seg.bounds();
            [b.min.x, b.min.y, b.max.x, b.max.y]
        };
        let near = |got: [f64; 4], want: [f64; 4]| {
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
                "{got:?} {want:?}"
            );
        };
        let arc = |start: f64, sweep: f64| Seg2::Arc {
            center: v(10.0, 20.0),
            radius: 5.0,
            start,
            sweep,
        };
        near(
            boxed(Seg2::Line {
                a: v(3.0, 1.0),
                b: v(-1.0, 2.0),
            }),
            [-1.0, 1.0, 3.0, 2.0],
        );
        near(boxed(arc(0.0, FRAC_PI_2)), [10.0, 20.0, 15.0, 25.0]);
        near(boxed(arc(FRAC_PI_2, PI)), [5.0, 15.0, 10.0, 25.0]);
        near(boxed(arc(0.0, -FRAC_PI_2)), [10.0, 15.0, 15.0, 20.0]);
        near(boxed(arc(0.0, TAU)), [5.0, 15.0, 15.0, 25.0]);
        near(boxed(arc(0.0, -TAU)), [5.0, 15.0, 15.0, 25.0]);
        near(
            boxed(arc(TAU + 0.1, 0.2)),
            [
                10.0 + 5.0 * det::cos(0.3),
                20.0 + 5.0 * det::sin(0.1),
                10.0 + 5.0 * det::cos(0.1),
                20.0 + 5.0 * det::sin(0.3),
            ],
        );
        near(
            boxed(arc(3.0, 1.0)),
            [
                5.0,
                20.0 + 5.0 * det::sin(4.0),
                10.0 + 5.0 * det::cos(4.0),
                20.0 + 5.0 * det::sin(3.0),
            ],
        );
        near(
            boxed(Seg2::Cubic {
                p0: v(0.0, 0.0),
                p1: v(0.0, 10.0),
                p2: v(10.0, 10.0),
                p3: v(10.0, 0.0),
            }),
            [0.0, 0.0, 10.0, 7.5],
        );
    }

    /// #34336: a curve's box is where it turns, to round-off, not its polyline's, which falls
    /// short by up to the chord error. The cubic (2,5), (14,5), (14,15), (2,15) turns at x = 11
    /// for t = 1/2; a polyline within a thousandth reads about 10.99924. The conic of weight 1/2
    /// from (1/2, -√3/2) by (2, 0) to (1/2, √3/2) is the unit circle's third, its x turning at 1
    /// when t = 1/2 (its derivative's numerator linear there). The quartic of x controls 0, 4, 8,
    /// 4, 0 is x = 16 s (1 + s) for s = t (1 - t), 5 at t = 1/2; y = 4t. Its box is never
    /// smaller and larger by at most a billionth of its largest coordinate (8), and round-off.
    #[test]
    fn a_curves_bounds_are_where_it_turns() {
        let v = Vec2::new;
        let boxed = |seg: Seg2| {
            let b = seg.bounds();
            [b.min.x, b.min.y, b.max.x, b.max.y]
        };
        let exact = |got: [f64; 4], want: [f64; 4]| {
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-12),
                "{got:?} {want:?}"
            );
        };
        exact(
            boxed(Seg2::Cubic {
                p0: v(2.0, 5.0),
                p1: v(14.0, 5.0),
                p2: v(14.0, 15.0),
                p3: v(2.0, 15.0),
            }),
            [2.0, 5.0, 11.0, 15.0],
        );
        let h = det::sqrt(3.0) / 2.0;
        exact(
            boxed(Seg2::Conic {
                a: v(0.5, -h),
                apex: v(2.0, 0.0),
                b: v(0.5, h),
                w: 0.5,
            }),
            [0.5, -h, 1.0, h],
        );
        let quartic = bezier(&[
            v(0.0, 0.0),
            v(4.0, 1.0),
            v(8.0, 2.0),
            v(4.0, 3.0),
            v(0.0, 4.0),
        ])
        .unwrap();
        assert!(matches!(quartic, Seg2::Bezier { n: 4, .. }));
        let got = boxed(quartic);
        let want = [0.0, 0.0, 5.0, 4.0];
        assert!(
            got.iter()
                .zip(want)
                .enumerate()
                .all(|(i, (a, b))| if i < 2 {
                    *a <= b && b - a <= 1e-8
                } else {
                    *a >= b && a - b <= 1e-8
                }),
            "{got:?}"
        );
    }

    /// #34336: a region's box is its pieces' boxes together, so it follows a curve, not its
    /// controls. The cubic (2,5), (14,5), (14,15), (2,15) reaches x = 2/8 + 3·14/8 + 3·14/8 + 2/8
    /// = 11 at t = 1/2, its farthest; its controls reach 14. Closed by a line, the region is 9
    /// wide (2..11) and 10 high (5..15); with no pieces, the box is empty.
    #[test]
    fn a_regions_bounds_follow_its_curves() {
        let v = Vec2::new;
        let region = Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Cubic {
                        p0: v(2.0, 5.0),
                        p1: v(14.0, 5.0),
                        p2: v(14.0, 15.0),
                        p3: v(2.0, 15.0),
                    },
                    Seg2::Line {
                        a: v(2.0, 15.0),
                        b: v(2.0, 5.0),
                    },
                ],
            },
            holes: vec![],
        };
        let b = region.bounds();
        let got = [b.min.x, b.min.y, b.max.x, b.max.y];
        assert!(
            got.iter()
                .zip([2.0, 5.0, 11.0, 15.0])
                .all(|(a, w)| (a - w).abs() < 1e-3),
            "{got:?}"
        );
        assert!((b.size().x - 9.0).abs() < 2e-3, "{:?}", b.size());
        let empty = Region2 {
            outer: Loop2 { segs: vec![] },
            holes: vec![],
        };
        assert!(empty.bounds().is_empty());
    }

    #[test]
    fn inradius_of_rectangles_circles_and_rings() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-3 * b.max(1.0);
        let rect = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 4.0),
            Vec2::new(0.0, 4.0),
        ]);
        assert!(
            close(solid(rect.clone()).inradius(1e-3), 2.0),
            "{}",
            solid(rect.clone()).inradius(1e-3)
        );
        assert!(close(rect.inradius(1e-3), 2.0));
        let disc = Loop2::circle(Vec2::new(3.0, -2.0), 5.0);
        assert!(
            close(solid(disc.clone()).inradius(1e-4), 5.0),
            "{}",
            solid(disc).inradius(1e-4)
        );
        // A ring 10 to 6: the material is 4 wide (radius 2); the hole alone has radius 6.
        let ring = Region2 {
            outer: Loop2::circle(Vec2::ZERO, 10.0),
            holes: vec![Loop2::circle(Vec2::ZERO, 6.0).reversed()],
        };
        assert!(close(ring.inradius(1e-4), 2.0), "{}", ring.inradius(1e-4));
        assert!(close(ring.holes[0].inradius(1e-4), 6.0));
        assert_eq!(Region2::default().inradius(1e-3), 0.0);
    }

    #[test]
    fn regions_are_apart_only_when_nothing_meets_or_holds_another() {
        let gap = 1e-3;
        // Side by side, a millimetre apart.
        assert!(regions_apart(
            &[solid(square(0.0, 0.0, 5.0)), solid(square(6.0, 0.0, 5.0))],
            gap
        ));
        // Touching along a side, or at a corner, or closer than the gap: not apart.
        assert!(!regions_apart(
            &[solid(square(0.0, 0.0, 5.0)), solid(square(5.0, 0.0, 5.0))],
            gap
        ));
        assert!(!regions_apart(
            &[solid(square(0.0, 0.0, 5.0)), solid(square(5.0, 5.0, 5.0))],
            gap
        ));
        assert!(!regions_apart(
            &[
                solid(square(0.0, 0.0, 5.0)),
                solid(square(5.0005, 0.0, 5.0))
            ],
            gap
        ));
        // Overlapping, or one inside another: not apart.
        assert!(!regions_apart(
            &[solid(square(0.0, 0.0, 5.0)), solid(square(3.0, 3.0, 5.0))],
            gap
        ));
        assert!(!regions_apart(
            &[solid(square(0.0, 0.0, 10.0)), solid(square(2.0, 2.0, 2.0))],
            gap
        ));
        // Inside another's hole, clear of its edge: apart (a letter in the middle of an O).
        let ring = Region2 {
            outer: square(0.0, 0.0, 10.0),
            holes: vec![square(2.0, 2.0, 6.0).reversed()],
        };
        assert!(regions_apart(
            &[ring.clone(), solid(square(4.0, 4.0, 2.0))],
            gap
        ));
        // Filling the hole: its edge is the hole's.
        assert!(!regions_apart(&[ring, solid(square(2.0, 2.0, 6.0))], gap));
        // Curved boundaries: two circles a little apart, then touching.
        assert!(regions_apart(
            &[
                solid(Loop2::circle(Vec2::ZERO, 1.0)),
                solid(Loop2::circle(Vec2::new(2.01, 0.0), 1.0))
            ],
            gap
        ));
        assert!(!regions_apart(
            &[
                solid(Loop2::circle(Vec2::ZERO, 1.0)),
                solid(Loop2::circle(Vec2::new(2.0, 0.0), 1.0))
            ],
            gap
        ));
        // Nothing to compare, and nonsense gaps.
        assert!(regions_apart(&[], gap) && regions_apart(&[solid(square(0.0, 0.0, 1.0))], gap));
        assert!(!regions_apart(
            &[solid(square(0.0, 0.0, 1.0)), solid(square(5.0, 0.0, 1.0))],
            f64::NAN
        ));
    }

    #[test]
    fn closest_line_projection_and_degeneracy() {
        let line = Seg2::Line {
            a: Vec2::new(-3.0, 4.0),
            b: Vec2::new(7.0, 4.0),
        };
        for (p, t) in [
            (Vec2::new(-9.0, 20.0), 0.0),
            (Vec2::new(2.0, -5.0), 0.5),
            (Vec2::new(15.0, 4.0), 1.0),
        ] {
            assert_eq!(line.closest_param(p), t);
            assert_eq!(line.reversed().closest_param(p), 1.0 - t);
        }
        let a = Vec2::new(1e100, -1e100);
        let b = a + Vec2::new(1e90, 2e90);
        let large = Seg2::Line { a, b };
        assert!((large.closest_param(a.lerp(b, 0.5)) - 0.5).abs() < 1e-6);
        assert_eq!(Seg2::Line { a, b: a }.closest_param(Vec2::ZERO), 0.0);
        let tiny = Seg2::Line {
            a: Vec2::ZERO,
            b: Vec2::new(1e-12, 0.0),
        };
        assert_eq!(tiny.closest_param(Vec2::new(0.5e-12, 1.0)), 0.5);
        for line in [line, line.reversed(), tiny] {
            for k in 0..53 {
                let p = Vec2::new(f64::from(k * 17 % 37) - 18.0, f64::from(k * 31 % 29) - 14.0);
                let closest = line.point_at(line.closest_param(p)).dist(p);
                let dense = (0..=8192)
                    .map(|i| line.point_at(f64::from(i) / 8192.0).dist(p))
                    .fold(f64::INFINITY, f64::min);
                assert!(closest <= dense + 1e-12);
            }
        }
    }

    fn sampled_closest(s: &Seg2, p: Vec2) -> f64 {
        let mut t = (0..=64)
            .map(|i| f64::from(i) / 64.0)
            .min_by(|x, y| s.point_at(*x).dist(p).total_cmp(&s.point_at(*y).dist(p)))
            .unwrap_or(0.0);
        for _ in 0..30 {
            let (q, d) = (s.point_at(t), s.derivative(t));
            let (d2, h) = (
                (s.derivative((t + 1e-6).min(1.0)) - s.derivative((t - 1e-6).max(0.0))) / 2e-6,
                q - p,
            );
            let df = d.dot(d) + h.dot(d2);
            if df.abs() < 1e-300 {
                break;
            }
            let nt = (t - h.dot(d) / df).clamp(0.0, 1.0);
            if (nt - t).abs() < 1e-14 {
                t = nt;
                break;
            }
            t = nt;
        }
        t
    }

    #[test]
    fn closest_projection_preserves_clearance_tolerance_and_generic_fallback() {
        use std::f64::consts::TAU;
        let curves = [
            Seg2::Line {
                a: Vec2::new(-4.0, 7.0),
                b: Vec2::new(3.0, -2.0),
            },
            Seg2::Arc {
                center: Vec2::new(3.0, -2.0),
                radius: 6.0,
                start: 5.9,
                sweep: 1.3,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: 0.2,
                sweep: -TAU,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: 0.0,
                sweep: TAU,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: 0.0,
                sweep: 0.0,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: 0.0,
                sweep: 1e-12,
            },
            Seg2::Cubic {
                p0: Vec2::ZERO,
                p1: Vec2::new(2.0, 7.0),
                p2: Vec2::new(6.0, -3.0),
                p3: Vec2::new(8.0, 4.0),
            },
        ];
        for (i, s) in curves.iter().enumerate() {
            for k in 0..101 {
                let p = Vec2::new(f64::from(k * 17 % 37) - 18.0, f64::from(k * 31 % 29) - 14.0);
                let old = sampled_closest(s, p);
                let new = s.closest_param(p);
                // Curves other than lines and arcs keep today's answer wherever it was the nearest.
                if i >= curves.len() - 1
                    && s.point_at(old).dist(p) <= s.point_at(new).dist(p) + 1e-10
                {
                    assert!((new - old).abs() < 1e-9, "{s:?} {p:?}");
                }
                assert!(s.point_at(new).dist(p) <= s.point_at(old).dist(p) + 1e-10);
                let on_curve = s.point_at(f64::from(k) / 100.0);
                assert!(s.point_at(s.closest_param(on_curve)).dist(on_curve) < 1e-9);
            }
        }
        // A full circle's points just before its start, either way round: nearest just before
        // its end, not at its start (Newton from the start stays held there).
        for sweep in [TAU, -TAU] {
            let circle = Seg2::Arc {
                center: Vec2::new(1.0, 2.0),
                radius: 5.0,
                start: 0.6131,
                sweep,
            };
            for delta in [1e-4, 0.01, 0.04] {
                let before = 0.6131 - delta * sweep.signum();
                let p = Vec2::new(1.0, 2.0) + Vec2::from_angle(before) * 4.99;
                assert!(
                    (circle.point_at(circle.closest_param(p)).dist(p) - 0.01).abs() < 1e-9,
                    "sweep {sweep}, {delta}"
                );
            }
        }
    }

    /// The parts of a segment that no cover runs along: a line half covered leaves its other half,
    /// an arc covered at both ends leaves the middle, covers that overlap count once, a cover that
    /// only crosses or touches the segment covers nothing, and nothing covered leaves it whole.
    #[test]
    fn uncovered_by_leaves_the_parts_no_cover_runs_along() {
        let v = Vec2::new;
        let line = |a: (f64, f64), b: (f64, f64)| Seg2::Line {
            a: v(a.0, a.1),
            b: v(b.0, b.1),
        };
        let total = |pieces: &[Seg2]| pieces.iter().map(Seg2::length).sum::<f64>();
        let base = line((0.0, 0.0), (10.0, 0.0));
        let tol = 1e-3;
        // Half covered: the other half is left, from 5 to 10.
        let rest = base.uncovered_by(&[line((0.0, 0.0), (5.0, 0.0))], tol);
        assert_eq!(rest.len(), 1);
        assert!((total(&rest) - 5.0).abs() < 1e-9, "{rest:?}");
        assert!((rest[0].start().x - 5.0).abs() < 1e-9 && (rest[0].end().x - 10.0).abs() < 1e-9);
        // The ends covered, the middle left; overlapping covers and a cover given twice count once.
        let middle = base.uncovered_by(
            &[
                line((0.0, 0.0), (3.0, 0.0)),
                line((2.0, 0.0), (4.0, 0.0)),
                line((8.0, 0.0), (10.0, 0.0)),
                line((8.0, 0.0), (10.0, 0.0)),
            ],
            tol,
        );
        assert_eq!(middle.len(), 1);
        assert!((total(&middle) - 4.0).abs() < 1e-9, "{middle:?}");
        // Covered all along, however it is cut up: nothing is left.
        assert!(
            base.uncovered_by(
                &[line((0.0, 0.0), (6.0, 0.0)), line((6.0, 0.0), (10.0, 0.0))],
                tol
            )
            .is_empty()
        );
        // A cover that crosses it, or touches it with an end, covers nothing; no cover, nothing
        // covered: the whole segment comes back.
        for covers in [
            vec![],
            vec![line((5.0, -3.0), (5.0, 3.0))],
            vec![line((5.0, 0.0), (5.0, 3.0))],
        ] {
            let whole = base.uncovered_by(&covers, tol);
            assert_eq!(whole.len(), 1, "{covers:?}");
            assert!((total(&whole) - 10.0).abs() < 1e-9);
        }
        // A part no longer than the tolerance is not a piece.
        assert!(
            base.uncovered_by(&[line((0.0, 0.0), (9.9995, 0.0))], tol)
                .is_empty()
        );
        // An arc covered at both ends: a three-quarter circle, covered for its first and last
        // quarter turns of 90 degrees, leaves the 90 degrees in the middle.
        let arc = Seg2::Arc {
            center: v(0.0, 0.0),
            radius: 10.0,
            start: 0.0,
            sweep: 3.0 * FRAC_PI_2,
        };
        let covers = [arc.part(0.0, 1.0 / 3.0), arc.part(2.0 / 3.0, 1.0)];
        let middle = arc.uncovered_by(&covers, tol);
        assert_eq!(middle.len(), 1);
        assert!(
            (total(&middle) - 10.0 * FRAC_PI_2).abs() < 1e-6,
            "{middle:?}"
        );
        assert!(
            arc.uncovered_by(&[arc.part(0.0, 0.5), arc.part(0.5, 1.0)], tol)
                .is_empty()
        );
    }

    /// A point's distance from a segment is from the segment as drawn: past a line's end or an
    /// arc's end it is the distance to that end, not to the rest of the line or circle.
    #[test]
    fn distance_to_is_from_the_segment_as_drawn() {
        let v = Vec2::new;
        let line = Seg2::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
        };
        assert!((line.distance_to(v(5.0, 3.0)) - 3.0).abs() < 1e-12);
        assert!(
            (line.distance_to(v(13.0, 4.0)) - 5.0).abs() < 1e-12,
            "past the end, from the end"
        );
        let quarter = Seg2::Arc {
            center: v(0.0, 0.0),
            radius: 10.0,
            start: 0.0,
            sweep: FRAC_PI_2,
        };
        assert!(quarter.distance_to(v(0.0, 10.0)) < 1e-9, "on the arc");
        assert!(
            (quarter.distance_to(v(-10.0, 0.0)) - 200f64.sqrt()).abs() < 1e-9,
            "on the circle past the arc, from its end"
        );
    }

    #[test]
    fn closest_param_finds_the_nearest_part_of_the_curve() {
        use std::f64::consts::{FRAC_1_SQRT_2, TAU};
        let v = Vec2::new;
        // The lowest sample is on the wrong part of the curve (#10007).
        let doubled = Seg2::Cubic {
            p0: v(0.0, 0.0),
            p1: v(100.0, 10.0),
            p2: v(-90.0, 10.0),
            p3: v(10.0, 0.0),
        };
        let p = v(10.0, 1.0);
        assert!(
            (doubled.closest_param(p) - 0.0372).abs() < 1e-3
                && doubled.point_at(doubled.closest_param(p)).dist(p) < 0.08
        );
        // The lowest sample is the answer, its end, and Newton must not walk away from it.
        let s = Seg2::Cubic {
            p0: v(0.0, 0.0),
            p1: v(2.0, 7.0),
            p2: v(6.0, -3.0),
            p3: v(8.0, 4.0),
        };
        assert_eq!(s.closest_param(v(4.75, 13.0)), 1.0);
        // A closed curve, which has no exact answer to use, is searched from both ends.
        let closed = Seg2::Cubic {
            p0: v(0.0, 0.0),
            p1: v(30.0, 20.0),
            p2: v(-30.0, 20.0),
            p3: v(0.0, 0.0),
        };
        let (start, end) = (closed.point_at(1e-3), closed.point_at(1.0 - 1e-3));
        assert!(
            (closed.closest_param(start) - 1e-3).abs() < 1e-9
                && (closed.closest_param(end) - (1.0 - 1e-3)).abs() < 1e-9
        );
        // A loop tighter than a sample: Newton must stay beside its sample, or it lands far from it.
        let looped = Seg2::Cubic {
            p0: v(0.0, 0.0),
            p1: v(440.96668404407825, 8.394467272561808),
            p2: v(-444.93401227675724, 8.394467272561808),
            p3: v(1.5292259603454506, 0.0),
        };
        let p = v(126.39305028911927, 4.398065468717801);
        assert!(looped.point_at(looped.closest_param(p)).dist(p) < 1e-5);
        // A heavy weight rushes the parameter, but refining still ends at the nearest point.
        let a = v(0.9110380263611129, -9.82486500633782);
        let (apex, b) = (
            v(-78.51917171728384, -76.49370802914093),
            v(6.049669594010543, 8.821535281358884),
        );
        let heavy = Seg2::Conic {
            a,
            apex,
            b,
            w: 7243.232077589842,
        };
        let p = v(6.049585703470391, 8.821579216771788);
        assert!(heavy.point_at(heavy.closest_param(p)).dist(p) < 1e-4);
        // A point on the curve is found exactly, also when the last step rounds to no step at all.
        let (a, apex) = (
            v(19.33004733688409, 2.4328030999200934),
            v(16.965885683593374, 10.075495012924941),
        );
        let oval = Seg2::Conic {
            a,
            apex,
            b: v(2.6358383467092836, 5.642691913004848),
            w: FRAC_1_SQRT_2,
        };
        let p = v(4.9066583889092845, 6.2420408748003124);
        assert!(oval.point_at(oval.closest_param(p)).dist(p) < 1e-12);
        // An arc outside its sweep answers with its nearer end.
        let quarter = Seg2::Arc {
            center: Vec2::ZERO,
            radius: 2.0,
            start: 0.0,
            sweep: TAU / 4.0,
        };
        assert_eq!(
            (
                quarter.closest_param(v(3.0, -0.1)),
                quarter.closest_param(v(-0.1, 3.0))
            ),
            (0.0, 1.0)
        );
        assert_eq!(quarter.reversed().closest_param(v(3.0, -0.1)), 1.0);
    }

    /// Two parts of a curve the same distance away: the answer stays the one found first, whatever
    /// the last bit of the two distances says.
    #[test]
    fn closest_param_keeps_the_first_of_two_equally_near_parts() {
        let v = Vec2::new;
        let arch = Seg2::Cubic {
            p0: v(0.0, 0.0),
            p1: v(0.3, 10.0),
            p2: v(9.7, 10.0),
            p3: v(10.0, 0.0),
        };
        for k in 0..400 {
            let p = v(5.0, f64::from(k) * 0.0173 - 3.0);
            assert!(
                (arch.closest_param(p) - sampled_closest(&arch, p)).abs() < 1e-9,
                "{p:?}"
            );
        }
    }

    /// Random curves, sharp bends and closed ones among them, and points anywhere, near them and
    /// beside their ends, against a dense search.
    #[test]
    fn closest_param_is_never_further_than_a_dense_search() {
        use std::f64::consts::TAU;
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut unit = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..60 {
            let mut at = |r: f64| Vec2::new((unit() * 2.0 - 1.0) * r, (unit() * 2.0 - 1.0) * r);
            let (p0, p3) = (at(10.0), at(10.0));
            let mut control = [Vec2::ZERO; MAX_BEZIER_CTRL];
            for q in &mut control {
                *q = at(30.0);
            }
            let (center, radius) = (at(5.0), 0.5 + at(10.0).x.abs());
            let curves = [
                Seg2::Cubic {
                    p0,
                    p1: at(10.0),
                    p2: at(10.0),
                    p3,
                },
                Seg2::Cubic {
                    p0,
                    p1: at(200.0),
                    p2: at(200.0),
                    p3,
                },
                Seg2::Cubic {
                    p0,
                    p1: at(30.0),
                    p2: at(30.0),
                    p3: p0,
                },
                Seg2::Conic {
                    a: p0,
                    apex: at(50.0),
                    b: p3,
                    w: det::powf(10.0, at(2.0).x),
                },
                Seg2::Bezier { n: 9, p: control },
                Seg2::Arc {
                    center,
                    radius,
                    start: at(20.0).x,
                    sweep: at(TAU).x,
                },
                Seg2::Arc {
                    center,
                    radius,
                    start: at(20.0).x,
                    sweep: TAU.copysign(at(1.0).x),
                },
            ];
            for s in curves {
                for p in [
                    at(60.0),
                    s.point_at(at(0.5).x + 0.5) + at(2.0),
                    s.start() + at(0.5),
                    s.end() + at(0.5),
                ] {
                    let closest = s.point_at(s.closest_param(p)).dist(p);
                    let dense = (0..=2048)
                        .map(|i| s.point_at(f64::from(i) / 2048.0).dist(p))
                        .fold(f64::INFINITY, f64::min);
                    assert!(
                        closest <= dense + 1e-9 * (1.0 + dense),
                        "{s:?} {p:?}: {closest} against {dense}"
                    );
                }
            }
        }
    }

    /// Nonsense in, a parameter on the curve out: a caller feeds the answer straight to `point_at`.
    #[test]
    fn closest_param_of_hostile_input_stays_in_range() {
        use std::f64::consts::TAU;
        let v = Vec2::new;
        let big = f64::MAX / 4.0;
        let nan = v(f64::NAN, 1.0);
        let curves = [
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: 0.0,
                sweep: 0.0,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 0.0,
                start: 0.0,
                sweep: 1.0,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: -2.0,
                start: 0.0,
                sweep: 1.0,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: 0.0,
                sweep: 2.0 * TAU,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: big,
                sweep: 1.0,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: f64::INFINITY,
                start: 0.0,
                sweep: 1.0,
            },
            Seg2::Arc {
                center: nan,
                radius: 2.0,
                start: 0.0,
                sweep: 1.0,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 2.0,
                start: f64::NAN,
                sweep: f64::NAN,
            },
            Seg2::Cubic {
                p0: Vec2::ZERO,
                p1: Vec2::ZERO,
                p2: Vec2::ZERO,
                p3: Vec2::ZERO,
            },
            Seg2::Cubic {
                p0: nan,
                p1: Vec2::ZERO,
                p2: v(1.0, 1.0),
                p3: v(2.0, 0.0),
            },
            Seg2::Cubic {
                p0: v(big, big),
                p1: v(-big, big),
                p2: v(big, -big),
                p3: v(-big, -big),
            },
            Seg2::Conic {
                a: Vec2::ZERO,
                apex: v(1.0, 1.0),
                b: v(2.0, 0.0),
                w: f64::NAN,
            },
            Seg2::Conic {
                a: Vec2::ZERO,
                apex: v(1.0, 1.0),
                b: v(2.0, 0.0),
                w: -1.0,
            },
        ];
        for s in curves {
            for p in [
                Vec2::ZERO,
                v(3.0, -1.0),
                nan,
                v(f64::INFINITY, 0.0),
                v(big, -big),
            ] {
                let t = s.closest_param(p);
                assert!((0.0..=1.0).contains(&t), "{s:?} {p:?}: {t}");
            }
        }
        // A negative radius is a point on the far side of the centre, and still gets the nearest.
        let flipped = Seg2::Arc {
            center: Vec2::ZERO,
            radius: -2.0,
            start: 0.0,
            sweep: 1.0,
        };
        assert!((flipped.closest_param(Vec2::from_angle(0.5) * -3.0) - 0.5).abs() < 1e-6);
    }

    /// The sweep visits only the edges crossing each slab; it must give the triangles that
    /// testing every edge against every slab gives, for a finely sampled ring too (#164).
    #[test]
    fn triangulation_sweep_matches_every_edge_against_every_slab() {
        fn every_edge(r: &Region2, tol: f64) -> Vec<[Vec2; 3]> {
            let mut edges = Vec::new();
            for l in r.loops() {
                let pl = l.polyline(tol);
                for i in 0..pl.len() {
                    let (a, b) = (pl[i], pl[(i + 1) % pl.len()]);
                    if (a.y - b.y).abs() > 1e-12 {
                        edges.push(if a.y < b.y { (a, b) } else { (b, a) });
                    }
                }
            }
            let mut ys: Vec<f64> = edges
                .iter()
                .flat_map(|(a, b): &(Vec2, Vec2)| [a.y, b.y])
                .collect();
            ys.sort_by(f64::total_cmp);
            ys.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
            let x_at =
                |e: &(Vec2, Vec2), y: f64| e.0.x + (y - e.0.y) / (e.1.y - e.0.y) * (e.1.x - e.0.x);
            let mut out = Vec::new();
            for w in ys.windows(2) {
                let ym = (w[0] + w[1]) * 0.5;
                let mut span: Vec<_> = edges
                    .iter()
                    .filter(|e| e.0.y <= ym && e.1.y >= ym)
                    .collect();
                span.sort_by(|a, b| x_at(a, ym).total_cmp(&x_at(b, ym)));
                for pair in span.chunks(2) {
                    let [l, r] = pair else { continue };
                    let (a, b) = (
                        Vec2::new(x_at(l, w[0]), w[0]),
                        Vec2::new(x_at(r, w[0]), w[0]),
                    );
                    let (c, d) = (
                        Vec2::new(x_at(r, w[1]), w[1]),
                        Vec2::new(x_at(l, w[1]), w[1]),
                    );
                    out.extend([[a, b, c], [a, c, d]]);
                }
            }
            out
        }
        let comb = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(9.0, 0.0),
            Vec2::new(9.0, 6.0),
            Vec2::new(7.0, 2.0),
            Vec2::new(5.0, 7.0),
            Vec2::new(3.0, 2.5),
            Vec2::new(1.0, 6.0),
        ]);
        let ring = Region2 {
            outer: Loop2::circle(Vec2::ZERO, 45.0),
            holes: vec![Loop2::circle(Vec2::ZERO, 40.0).reversed()],
        };
        let regions = [
            Region2 {
                outer: comb,
                holes: vec![Loop2::circle(Vec2::new(4.5, 1.2), 0.6).reversed()],
            },
            ring,
        ];
        for (r, tol) in regions.iter().zip([1e-3, 1e-4]) {
            let tris = r.triangulate(tol);
            assert!(tris.len() > 100);
            assert_eq!(tris, every_edge(r, tol));
        }
    }

    #[test]
    fn a_prepared_region_answers_as_its_loops_polylines_do() {
        // A plate with two round holes and a triangular one, and a disc, at random points (fixed
        // seed), at each loop's polyline corners and on its segments, at the holes' centres, and
        // at points that are not finite or huge.
        let holes = vec![
            Loop2::circle(Vec2::new(10.0, 10.0), 3.0),
            Loop2::circle(Vec2::new(25.0, 15.0), 2.5),
            Loop2::polygon(&[
                Vec2::new(30.0, 22.0),
                Vec2::new(36.0, 22.0),
                Vec2::new(33.0, 27.0),
            ]),
        ];
        let regions = [
            Region2 {
                outer: square(0.0, 0.0, 40.0),
                holes,
            },
            Region2 {
                outer: Loop2::circle(Vec2::new(5.0, 5.0), 4.0),
                holes: vec![],
            },
        ];
        let mut seed = 29_950_u64;
        let mut unit = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut points: Vec<Vec2> = (0..400)
            .map(|_| Vec2::new(50.0 * unit() - 5.0, 50.0 * unit() - 5.0))
            .collect();
        for r in &regions {
            for l in r.loops() {
                points.extend(l.polyline(1e-3).iter().copied());
                points.extend(
                    l.segs
                        .iter()
                        .flat_map(|s| [0.0, 0.25, 0.5].map(|t| s.point_at(t))),
                );
            }
        }
        points.extend([
            Vec2::new(10.0, 10.0),
            Vec2::new(25.0, 15.0),
            Vec2::new(f64::NAN, 1.0),
            Vec2::new(f64::INFINITY, 1.0),
            Vec2::new(1e300, 1.0),
        ]);
        let mut inside = 0;
        for r in &regions {
            let prepared = r.prepared();
            for p in &points {
                let want = r.outer.polyline(1e-3).contains(*p)
                    && !r.holes.iter().any(|h| h.polyline(1e-3).contains(*p));
                assert_eq!(prepared.contains(*p), want, "{p:?}");
                assert_eq!(r.contains(*p), want, "{p:?}");
                inside += usize::from(want);
            }
        }
        assert!(inside > 50, "{inside}");
    }

    #[test]
    fn triangulated_area() {
        let sq = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 8.0),
            Vec2::new(5.0, 3.0),
            Vec2::new(0.0, 8.0),
        ]);
        let r = Region2 {
            outer: sq,
            holes: vec![Loop2::circle(Vec2::new(3.0, 1.5), 1.0).reversed()],
        };
        let tris = r.triangulate(1e-3);
        let a: f64 = tris
            .iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).abs() * 0.5)
            .sum();
        // The circle is a polyline within the tolerance, so the areas agree to about that.
        assert!(
            (a - r.area()).abs() < 1e-3 * r.area(),
            "{a} vs {}",
            r.area()
        );
        for [a, b, c] in &tris {
            let m = (*a + *b + *c) / 3.0;
            assert!(
                (*b - *a).cross(*c - *a).abs() < 1e-12 || r.contains(m),
                "{m:?}"
            );
        }
    }

    #[test]
    fn areas() {
        let sq = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 3.0),
            Vec2::new(0.0, 3.0),
        ]);
        assert!((sq.signed_area() - 12.0).abs() < 1e-12);
        assert!((sq.reversed().signed_area() + 12.0).abs() < 1e-12);
        let c = Loop2::circle(Vec2::new(5.0, 5.0), 2.0);
        assert!((c.signed_area() - PI * 4.0).abs() < 1e-9);
        assert!(c.is_closed(1e-9));
        let r = Region2 {
            outer: Loop2::circle(Vec2::ZERO, 10.0),
            holes: vec![Loop2::circle(Vec2::ZERO, 5.0).reversed()],
        };
        assert!((r.area() - PI * 75.0).abs() < 1e-9);
        let ip = r.interior_point();
        assert!(r.contains(ip), "{ip:?}");
        assert!(sq.contains(Vec2::new(1.0, 1.0)) && !sq.contains(Vec2::new(5.0, 1.0)));
        assert!(sq.centroid().dist(Vec2::new(2.0, 1.5)) < 1e-9);
    }

    /// A profile far from the origin has the area and centre it has at the origin: they are
    /// summed about a point of the loop, not about the origin, whose terms are the distance
    /// squared (and cubed) and round away a small loop's digits.
    #[test]
    fn areas_and_centres_far_from_the_origin() {
        for far in [0.0, 1e3, 1e5, 1e7] {
            let o = Vec2::new(far, 0.7 * far);
            let outer = square(o.x, o.y, 10.0);
            let hole = square(o.x + 2.0, o.y + 2.0, 2.0).reversed();
            let plate = Region2 {
                outer: outer.clone(),
                holes: vec![hole],
            };
            let ring = Loop2::circle(o + Vec2::new(5.0, 5.0), 5.0);
            let tiny = square(o.x, o.y, 0.01);
            assert!(
                (outer.signed_area() - 100.0).abs() < 1e-6,
                "{far}: square area {}",
                outer.signed_area()
            );
            assert!(
                (tiny.signed_area() - 1e-4).abs() < 1e-8,
                "{far}: 0.01 mm square area {}",
                tiny.signed_area()
            );
            assert!(
                (ring.signed_area() - 25.0 * PI).abs() < 1e-6,
                "{far}: circle area {}",
                ring.signed_area()
            );
            assert!(
                (plate.area() - 96.0).abs() < 1e-6,
                "{far}: plate area {}",
                plate.area()
            );
            let centre = outer.centroid() - o;
            assert!(
                centre.dist(Vec2::new(5.0, 5.0)) < 1e-6,
                "{far}: square centre off by {centre:?}"
            );
            let centre = ring.centroid() - o;
            assert!(
                centre.dist(Vec2::new(5.0, 5.0)) < 1e-6,
                "{far}: circle centre off by {centre:?}"
            );
            // (100 * 5 - 4 * 3) / 96 on each axis.
            let centre = plate.centroid() - o;
            let want = 488.0 / 96.0;
            assert!(
                centre.dist(Vec2::new(want, want)) < 1e-6,
                "{far}: plate centre off by {centre:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
