
    use super::*;

    /// A stepped block whose side is a wall, a cylindrical strip tangent to it and a slanted
    /// plane tangent to the strip along the line `(x, line[0], line[1])`, with the slant's
    /// outward unit normal `slant`; the step face is `top[0] x + top[1] z = top[2]` and the
    /// end face `end[0] x + end[1] z = end[2]`, the body below both.
    struct Step {
        line: [f64; 2],
        slant: [f64; 2],
        top: [f64; 3],
        end: [f64; 3],
    }

    /// End face square to the strip's axis.
    const SQUARE: Step = Step {
        line: [20.0, 30.0],
        slant: [12.0 / 13.0, -5.0 / 13.0],
        top: [1.0, 1.0, 46.0],
        end: [1.0, 0.0, 15.0],
    };
    /// Drafted end face.
    const DRAFTED: Step = Step {
        line: [20.0, 27.0],
        slant: [0.8, -0.6],
        top: [3.0, 4.0, 164.0],
        end: [12.0, 5.0, 337.0],
    };

    impl Step {
        /// The ball of radius `r` that touches the step face and the side on the tangent line
        /// of the strip with the slant: the section at which the round of the step face's
        /// edges crosses onto the slant. Side 0 is the step face (fixed), side 1 the side.
        fn seam(&self, r: f64) -> Section {
            let [sx, sz, sd] = self.top;
            let len = det::hypot(sx, sz);
            let step = Vec3::new(sx / len, 0.0, sz / len);
            let slant = Vec3::new(0.0, self.slant[0], self.slant[1]);
            // the centre is r under the slant at the line and r under the step face
            let (cy, cz) = (self.line[0] - r * slant.y, self.line[1] - r * slant.z);
            let cx = (sd - sz * cz - r * len) / sx;
            let centre = Point3::new(cx, cy, cz);
            Section {
                centre,
                feet: [centre + step * r, centre + slant * r],
                normal: step.cross(slant).unitize().unwrap(),
                station: 0.0,
            }
        }

        /// The end face against the seam's section at `r`, and the pattern.
        fn run_out(&self, r: f64) -> (SeamCut, Option<RunOut>) {
            let tol = 2.0e-5;
            let [ex, ez, ed] = self.end;
            let len = det::hypot(ex, ez);
            let normal = Vec3::new(ex / len, 0.0, ez / len);
            let point = Point3::new(ed / ex, 0.0, 0.0);
            let section = self.seam(r);
            let cut = seam_cut(&section, 1, point, normal, tol).unwrap();
            // the rail on the step face ends before the seam where the seam's foot on it is
            // past the end face
            let fixed_place = usize::from(cut.fixed_foot < 0.0);
            let cuts = [cut];
            let pattern = run_out_of(&cuts, fixed_place, tol);
            let [cut] = cuts;
            for (_, k) in &cut.crossings {
                assert!(normal.dot(*k - point).abs() < 1e-12, "{r}: {k:?}");
                assert!((k.distance(section.centre) - r).abs() < 1e-12, "{r}: {k:?}");
            }
            (cut, pattern)
        }

        /// The patterns on each side of the three thresholds: `r_e`, where the side rail's
        /// end on the end face reaches the smooth edge; `r1`, where the step face's rail
        /// does; `r_t`, where the end face last touches the seam's section.
        fn assert_thresholds(&self, r_e: f64, r1: f64, r_t: f64) {
            for (threshold, step) in [(r_e, 1e-4), (r1, 1e-4), (r_t, 1e-4)] {
                assert!(threshold - step > 0.0 && step < 0.01);
            }
            // below r_e the seam is past the end face on both rails: the walk meets no
            // transfer, and the section alone is no pattern
            let (cut, pattern) = self.run_out(r_e - 1e-4);
            assert!(cut.side_foot > 0.0 && cut.fixed_foot > 0.0, "{cut:?}");
            assert_eq!(pattern, None);
            // r_e to r1: the end face crosses the seam's section once
            for r in [r_e + 1e-4, 0.5 * (r_e + r1), r1 - 1e-4] {
                let (cut, pattern) = self.run_out(r);
                assert!(cut.side_foot < 0.0 && cut.fixed_foot > 0.0, "{r}: {cut:?}");
                let Some(RunOut::Chain { ks }) = pattern else {
                    panic!("{r}: {pattern:?}");
                };
                assert_eq!(ks.len(), 1, "{r}");
            }
            // r1 to r_t: twice, both feet before the end face
            for r in [r1 + 1e-4, 0.5 * (r1 + r_t), r_t - 1e-4] {
                let (cut, pattern) = self.run_out(r);
                assert!(cut.side_foot < 0.0 && cut.fixed_foot < 0.0, "{r}: {cut:?}");
                let Some(RunOut::Twice { k_plane, k_side }) = pattern else {
                    panic!("{r}: {pattern:?}");
                };
                // the crossing nearer the step face's foot is the plane's
                let section = self.seam(r);
                let fixed = *section.feet.first().unwrap();
                assert!(k_plane.distance(fixed) < k_side.distance(fixed), "{r}");
            }
            // past r_t: clear of the section, a chain of none
            for r in [r_t + 1e-4, 1.5 * r_t] {
                let (cut, pattern) = self.run_out(r);
                assert!(cut.crossings.is_empty(), "{r}: {cut:?}");
                assert_eq!(pattern, Some(RunOut::Chain { ks: Vec::new() }), "{r}");
            }
        }
    }

    /// The cut's own closed form against values worked out apart from the kernel (the same
    /// formula at 50 digits, and a scan of the definition's section arc): just past `r_t` the
    /// end face has both feet of the seam's section behind it by far more than the tolerance
    /// and crosses it nowhere, yet the arc between the feet comes within 1.06e-6 of it (own
    /// part 1; 1.16e-6 on the drafted one), under the tolerance (2e-5 here; the pass has 4e-5
    /// on the bodies of the strip-step tests, with the same outcomes). Such a section is
    /// not clear and the pattern is none, so the end is not planned; 1e-4 past `r_t` the arc
    /// is 1.06e-4 off and the section is clear.
    #[test]
    fn a_section_whose_arc_comes_within_the_tolerance_of_the_end_face_is_not_clear() {
        let tol = 2.0e-5;
        for (step, r, clearance, clear) in [
            (&SQUARE, 0.939_828_097_923_006_6, 1.064_025_502e-6, false),
            (&SQUARE, 0.939_927_097_923_006_5, 1.064_025_502e-4, true),
            (&SQUARE, 1.0, 0.064_025_502_36, true),
            (&DRAFTED, 1.459_160_173_662, 1.159_782_492e-6, false),
            (&DRAFTED, 1.459_259_173_662, 1.159_782_784e-4, true),
            (&DRAFTED, 1.5, 0.047_366_487_37, true),
        ] {
            let (cut, pattern) = step.run_out(r);
            assert!(cut.crossings.is_empty(), "{r}: {cut:?}");
            assert!(
                cut.side_foot < -0.5 && cut.fixed_foot < -0.02,
                "{r}: {cut:?}"
            );
            assert!(
                (-cut.highest - clearance).abs() < 1e-9 * clearance.max(1e-3),
                "{r}: {cut:?}"
            );
            assert_eq!(cut.clear(tol), clear, "{r}: {cut:?}");
            let expected = clear.then(|| RunOut::Chain { ks: Vec::new() });
            assert_eq!(pattern, expected, "{r}");
        }
    }

    /// Where the extremum of the circle along the plane's normal is not in the arc, the
    /// largest distance is a foot's.
    #[test]
    fn the_largest_distance_of_an_arc_whose_extremum_is_outside_it_is_at_a_foot() {
        let centre = Point3::new(0.0, 0.0, 0.0);
        let section = Section {
            centre,
            feet: [Point3::new(0.0, 1.0, 0.0), Point3::new(1.0, 0.0, 0.0)],
            normal: Vec3::new(0.0, 0.0, 1.0),
            station: 0.0,
        };
        // the plane x = 3 with its normal along -x - y: the extremum is opposite the arc
        let normal = Vec3::new(-1.0, -1.0, 0.0).unitize().unwrap();
        let cut = seam_cut(&section, 1, Point3::new(-3.0, 0.0, 0.0), normal, 2.0e-5).unwrap();
        assert!((cut.side_foot - cut.fixed_foot).abs() < 1e-15);
        assert!((cut.highest - cut.side_foot).abs() < 1e-15, "{cut:?}");
        // along +x + y it is at the arc's middle, a radius from the centre
        let cut = seam_cut(&section, 1, Point3::new(3.0, 0.0, 0.0), -normal, 2.0e-5).unwrap();
        let middle = 1.0 - 3.0 * std::f64::consts::FRAC_1_SQRT_2;
        assert!((cut.highest - middle).abs() < 1e-15, "{cut:?}");
        assert!(cut.highest > cut.side_foot + 0.29 && cut.clear(2.0e-5));
    }

    /// A quintic Bezier curve from (0, 0, 0) to (1, 0, 0) with `y = t (t - 1/2)^2 (t - 1)^2`:
    /// it is on its chord at both ends and the middle, with the chord's direction at the
    /// middle and the end, which is all a line test of three samples looks at, and 0.0115 off
    /// the chord at `t = 0.2`. It is not proved a line; the same control points flattened
    /// onto the chord are.
    #[test]
    fn a_spline_that_bows_between_the_samples_of_a_line_test_is_not_proved_a_line() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let quintic = |bow: f64| {
            let pw: Vec<CPoint> = [0.0, 0.05, -0.05, 0.025, 0.0, 0.0]
                .iter()
                .zip([0.0, 0.2, 0.4, 0.6, 0.8, 1.0])
                .map(|(y, x)| CPoint::new(x, bow * y, 0.0, NOW))
                .collect();
            let u = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
            Curve::from(BSplineCurve::from_data(3, 5, 11, 5, &pw, &u).unwrap())
        };
        let bowed = quintic(1.0);
        let off = bowed.evaluate_point(&k, 0.2).unwrap();
        assert!((off.x - 0.2).abs() < 1e-14 && (off.y - 0.2 * 0.09 * 0.64).abs() < 1e-14);
        // the sampled test takes it for a line
        assert!(bowed.is_line(&k, 3, CURVE_TOL).unwrap().is_some());
        assert_eq!(proven_line(&bowed).unwrap(), None);
        // within the tolerance of the chord, by its control points: a line
        for bow in [0.0, 1.0e-7] {
            let (point, vector) = proven_line(&quintic(bow)).unwrap().unwrap();
            assert_eq!(point, Point3::new(0.0, 0.0, 0.0));
            assert_eq!(vector, Vec3::new(1.0, 0.0, 0.0));
        }
        assert_eq!(proven_line(&quintic(1.0e-6)).unwrap(), None);
    }

    /// The roots on a face of a box: the rail on the top, with the ball against the wall
    /// `x = 10`, ends on the top's two edges square to the wall, a radius from it, each root
    /// dropped onto its edge by the edge's closest-point query. (That query polls no
    /// cancellation on a line; the stops it can return come from a proof-work allowance, which
    /// only the kernel crate can attach, so a stop is not injected here.)
    #[test]
    fn the_rail_on_a_box_s_top_ends_on_the_two_edges_square_to_the_wall() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let target = create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0).unwrap();
        let k = k;
        let (tol, r) = (2.0e-5, 1.0);
        let middle = Point3::new(5.0, 10.0, 15.0);
        // the faces z = 30 (rolled on) and x = 10 (the other support), the ball inside
        let support = |k: &Kernel, at: Point3| {
            let face = target
                .faces()
                .ids()
                .find(|&f| {
                    face_quadric(k, &target, f, tol).unwrap().is_some_and(|q| {
                        q.dir.dot(at - q.point).abs() < 1e-9 && q.dir.dot(at - middle).abs() > 1.0
                    })
                })
                .unwrap();
            let quadric = face_quadric(k, &target, face, tol).unwrap().unwrap();
            Support {
                face,
                quadric,
                offset: r * quadric.dir.dot(middle - quadric.point).signum(),
            }
        };
        let top = support(&k, Point3::new(5.0, 10.0, 30.0));
        let wall = support(&k, Point3::new(10.0, 10.0, 15.0));
        let (top_offset, wall_offset) = (
            top.offset_quadric(tol).unwrap(),
            wall.offset_quadric(tol).unwrap(),
        );
        let start = match spine_locus(&top_offset, &wall_offset, middle).unwrap() {
            Locus::Line { origin, .. } => origin,
            Locus::Trig { .. } => panic!("two planes"),
        };
        assert!(start.distance(Point3::new(9.0, 10.0, 29.0)) < 1e-12);
        let spine =
            spine_through(&top_offset, &wall_offset, start, Vec3::new(0.0, 1.0, 0.0)).unwrap();
        let search = |k: &Kernel| {
            let mut lazy = LazyBrep::from(&target);
            Reader {
                k,
                lazy: &mut lazy,
                tol,
                tangency: 0.01,
            }
            .candidates(0, &top, wall.face, &wall_offset, &spine, start)
        };
        // the rail on the top ends on its edges y = 0 and y = 20, a radius from the wall
        let all = search(&k).unwrap().unwrap();
        let mut feet: Vec<f64> = all.iter().map(|c| c.centre.y).collect();
        feet.sort_by(f64::total_cmp);
        assert_eq!(feet, [0.0, 20.0]);
        assert!(all
            .iter()
            .all(|c| c.clean && (c.centre.x - 9.0).abs() < 1e-12));
        for c in &all {
            let on_edge = edge::curve(&target, c.edge)
                .unwrap()
                .unwrap()
                .evaluate_point(&k, c.edge_param)
                .unwrap();
            assert!(on_edge.distance(Point3::new(9.0, c.centre.y, 30.0)) < 1e-12);
            assert!((c.advance - (c.centre.y - 10.0)).abs() < 1e-12, "{c:?}");
        }
    }

    /// The root isolation polls the kernel's cancellation: cancelled from its `n`-th poll on,
    /// it stops with the cancellation for every `n` up to the polls a whole search makes, and
    /// never returns fewer roots.
    #[test]
    fn the_root_isolation_stops_on_a_cancellation() {
        use crate::error::SolidError;
        use crate::kernel::CancelToken;
        let mut k = Kernel::default();
        // 0.1 + cos t + 0.5 sin t + 0.3 cos 2t + 0.2 sin 2t
        let h = [0.1, 1.0, 0.5, 0.3, 0.2];
        let roots = trig_roots(&k, h).unwrap().unwrap();
        assert_eq!(roots.len(), 2, "{roots:?}");
        for &t in &roots {
            assert!(trig_eval(h, t).0.abs() < 1e-14, "{t}");
        }
        let (mut stopped, mut finished) = (0, false);
        for n in 1..100_000_u64 {
            k.cancel = Some(CancelToken::after_polls(n));
            match trig_roots(&k, h) {
                Err(e) => {
                    assert!(matches!(e, SolidError::Cancelled { .. }), "{n}: {e:?}");
                    stopped += 1;
                }
                Ok(found) => {
                    // every poll of the search came before the token's `n`-th
                    assert_eq!(found.as_deref(), Some(roots.as_slice()), "{n}");
                    finished = true;
                    break;
                }
            }
        }
        // a search of this polynomial looks at tens of intervals and bisects twice
        assert!(finished && stopped > 100, "{stopped} searches stopped");
    }

    /// The end face square to the strip: `r_e = 1 / (5/13 + sqrt 2)`, `r1 = 1 / (5/13 + 1 /
    /// sqrt 2)`, and `r_t` from the definition worked out apart from the kernel.
    #[test]
    fn the_run_out_pattern_changes_at_the_three_thresholds_of_a_square_end() {
        let root2 = std::f64::consts::SQRT_2;
        let r_e = 1.0 / (5.0 / 13.0 + root2);
        let r1 = 1.0 / (5.0 / 13.0 + 0.5 * root2);
        assert!((r_e - 0.555_917_226_968_220_7).abs() < 1e-15);
        assert!((r1 - 0.915_983_966_731_538_4).abs() < 1e-15);
        SQUARE.assert_thresholds(r_e, r1, 0.939_827_097_923_006_6);
    }

    /// The drafted end face: 55/74, 10/7 and 1.459159173662.
    #[test]
    fn the_run_out_pattern_changes_at_the_three_thresholds_of_a_drafted_end() {
        DRAFTED.assert_thresholds(55.0 / 74.0, 10.0 / 7.0, 1.459_159_173_662);
    }

    /// The radii the body tests build or leave: 0.7 crosses the seam once and 0.93 twice
    /// (neither is kept yet), 1.0 and 2.0 are clear.
    #[test]
    fn the_run_out_patterns_of_the_radii_tested_on_bodies() {
        assert!(matches!(SQUARE.run_out(0.7).1, Some(RunOut::Chain { ks }) if ks.len() == 1));
        assert!(matches!(SQUARE.run_out(0.93).1, Some(RunOut::Twice { .. })));
        for r in [1.0, 2.0] {
            assert_eq!(SQUARE.run_out(r).1, Some(RunOut::Chain { ks: Vec::new() }));
        }
        assert!(matches!(
            DRAFTED.run_out(1.45).1,
            Some(RunOut::Twice { .. })
        ));
        for r in [1.5, 2.5] {
            assert_eq!(DRAFTED.run_out(r).1, Some(RunOut::Chain { ks: Vec::new() }));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
