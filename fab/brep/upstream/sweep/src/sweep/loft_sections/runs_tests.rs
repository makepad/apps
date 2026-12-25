
    use super::*;

    fn cubic(p: [[f64; 3]; 4]) -> SectionCurve {
        SectionCurve {
            degree: 3,
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            points: p.iter().map(|q| [q[0], q[1], q[2], 1.0]).collect(),
        }
    }

    /// The point of a section curve at `u` (de Boor through knot insertion to full multiplicity).
    fn at(c: &SectionCurve, u: f64) -> Vec3 {
        let (spans, widths) = beziers(c).unwrap();
        let a = c.knots[c.degree];
        let mut start = a;
        for (s, w) in spans.iter().zip(&widths) {
            if u <= start + w || std::ptr::eq(s, spans.last().unwrap()) {
                let (l, _) = split(s, ((u - start) / w).clamp(0.0, 1.0));
                return point(*l.last().unwrap());
            }
            start += w;
        }
        unreachable!()
    }

    /// The natural chord-length cubic through `pts` as Bézier spans (the sketch's fit spline).
    fn fit(pts: &[[f64; 3]]) -> Vec<SectionCurve> {
        let spans = crate::curve::fit_projection::fit_beziers(
            &pts.iter()
                .map(|p| crate::math::Vec2::new(p[0], p[1]))
                .collect::<Vec<_>>(),
            false,
        )
        .unwrap();
        spans
            .iter()
            .map(|s| cubic(s.map(|q| [q.x, q.y, pts[0][2]])))
            .collect()
    }

    /// A fit point spline's spans join into one curve that passes through the same points, C2:
    /// every joint knot is simple, on chord-length knots.
    #[test]
    fn a_fit_splines_spans_join_into_one_c2_curve_on_chord_knots() {
        let pts = [
            [0.0, -598.27, 0.0],
            [677.78, -566.21, 0.0],
            [1217.13, -396.47, 0.0],
            [1650.0, 1200.0, 0.0],
        ];
        let pieces = fit(&pts);
        let section = RunSection {
            pieces: pieces.clone(),
            joins: vec![true; 3],
        };
        let runs = loft_runs(std::slice::from_ref(&section), false, true).unwrap();
        let [run] = runs[0].as_slice() else {
            panic!("one run: {runs:?}")
        };
        let c = &run.curve;
        assert_eq!(run.pieces, vec![0, 1, 2]);
        assert_eq!(c.knots.len(), c.points.len() + 4);
        assert_eq!(
            interior(3, &c.knots)
                .iter()
                .map(|e| e.1)
                .collect::<Vec<_>>(),
            vec![1, 1],
            "{:?}",
            c.knots
        );
        let chords: Vec<f64> = pts
            .windows(2)
            .map(|w| {
                let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
                (dx * dx + dy * dy).sqrt()
            })
            .collect();
        let total: f64 = chords.iter().sum();
        let knots: Vec<f64> = interior(3, &c.knots).iter().map(|e| e.0).collect();
        assert!(
            (knots[0] - chords[0] / total).abs() < 1e-9
                && (knots[1] - (chords[0] + chords[1]) / total).abs() < 1e-9,
            "{knots:?}"
        );
        for (k, piece) in pieces.iter().enumerate() {
            for j in 0..=10 {
                let t = f64::from(j) / 10.0;
                let u = (chords.iter().take(k).sum::<f64>() + t * chords[k]) / total;
                assert!(at(c, u).distance(at(piece, t)) < 1e-9);
            }
        }
    }

    /// The cubic `c` (one Bézier span) cut at `t`: its two halves.
    fn halves(c: &SectionCurve, t: f64) -> (SectionCurve, SectionCurve) {
        let (l, r) = split(&c.points, t);
        let piece = |points: Vec<H>| SectionCurve {
            degree: 3,
            knots: c.knots.clone(),
            points,
        };
        (piece(l), piece(r))
    }

    /// Two fit splines lofted, the first's middle span cut where nothing was drawn, a hair from
    /// a joint of the second (as matching the sections cuts a spline, #25995). The cut is no
    /// joint of the first's own curve: it is removed, not moved to share a knot with the
    /// second's joint, which would leave it there as a crease. Every knot of both curves is
    /// simple, as each spline is C2.
    #[test]
    fn a_cut_no_curve_needs_shares_no_knot_and_leaves_no_crease() {
        let a = [
            [0.0, 0.0, 0.0],
            [10.0, 4.0, 0.0],
            [20.0, 3.0, 0.0],
            [30.0, 0.0, 0.0],
        ];
        let b = [
            [0.0, 0.0, 10.0],
            [7.0, 5.0, 10.0],
            [15.0, 6.0, 10.0],
            [23.0, 4.0, 10.0],
            [30.0, 0.0, 10.0],
        ];
        let chords = |pts: &[[f64; 3]]| -> Vec<f64> {
            pts.windows(2)
                .map(|w| {
                    let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
                    (dx * dx + dy * dy).sqrt()
                })
                .collect()
        };
        let (ca, cb) = (chords(&a), chords(&b));
        let (ta, tb): (f64, f64) = (ca.iter().sum(), cb.iter().sum());
        // The second's joint inside the first's middle span, and the cut there a hair after it.
        let joint = (cb[0] + cb[1]) / tb;
        let t = (joint * ta + 1e-9 * ta - ca[0]) / ca[1];
        assert!(t > 0.1 && t < 0.9, "{t}");
        let mut pieces = fit(&a);
        let (l, r) = halves(&pieces[1], t);
        pieces.splice(1..2, [l, r]);
        let sections = [
            RunSection {
                joins: vec![true; pieces.len()],
                pieces,
            },
            RunSection {
                pieces: fit(&b),
                joins: vec![true; 4],
            },
        ];
        let runs = loft_runs(&sections, false, true).unwrap();
        for (s, section) in runs.iter().enumerate() {
            let [run] = section.as_slice() else {
                panic!("one run: {section:?}")
            };
            let knots = interior(3, &run.curve.knots);
            assert!(knots.iter().all(|e| e.1 == 1), "{s}: {knots:?}");
        }
    }

    /// A cut no curve needs between two joints of different sections that share their mean,
    /// past the mean: the cut moves with its own chain's joint, so it stays before it and is
    /// still removed, leaving the shared joint and the second joint of each. Kept where it was,
    /// the joint moved past the cut, the column's knots lost their order and the loft was
    /// refused.
    #[test]
    fn a_cut_past_the_mean_of_a_shared_knot_moves_with_its_joint() {
        // Small sections (30 µm), so knots share within 1e-4 (the control gap over the length)
        // and a cut that close to a joint is still a piece the curve can lose.
        let a = [
            [0.0, 0.0, 0.0],
            [0.01, 0.004, 0.0],
            [0.02, 0.003, 0.0],
            [0.03, 0.003, 0.0],
        ];
        let chords = |pts: &[[f64; 3]]| -> Vec<f64> {
            pts.windows(2)
                .map(|w| {
                    let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
                    (dx * dx + dy * dy).sqrt()
                })
                .collect()
        };
        let ca = chords(&a);
        let ta: f64 = ca.iter().sum();
        let ja = ca[0] / ta;
        // The second the same but its last chord longer, so its first joint is 6e-5 before the
        // first's: they share their mean, 3e-5 before `ja`.
        let mut b = a;
        for q in &mut b {
            q[2] = 0.01;
        }
        b[3][0] += 6e-5 * ta * ta / (ca[0] - 6e-5 * ta);
        let cb = chords(&b);
        let jb = cb[0] / cb.iter().sum::<f64>();
        assert!((ja - jb - 6e-5).abs() < 1e-12, "{}", ja - jb);
        // The first's first span cut 1e-5 before its joint: past the mean.
        let t = (ja - 1e-5) * ta / ca[0];
        let mut pieces = fit(&a);
        let (l, r) = halves(&pieces[0], t);
        pieces.splice(0..1, [l, r]);
        let sections = [
            RunSection {
                joins: vec![true; pieces.len()],
                pieces,
            },
            RunSection {
                pieces: fit(&b),
                joins: vec![true; 3],
            },
        ];
        let runs = loft_runs(&sections, false, true).unwrap();
        for (s, section) in runs.iter().enumerate() {
            let [run] = section.as_slice() else {
                panic!("one run: {section:?}")
            };
            let knots = interior(3, &run.curve.knots);
            assert_eq!(knots.len(), 3, "{s}: {knots:?}");
        }
    }

    /// Unneeded breaks keep their place between the needed breaks round them (or an end).
    #[test]
    fn unneeded_breaks_follow_the_needed_ones_round_them() {
        let given = [0.2, 0.4, 0.5, 0.8];
        let needed = [false, true, false, false];
        let mut moved = [0.2, 0.3, 0.5, 0.8];
        carry_unneeded(&mut moved, &given, &needed);
        let want = [0.15, 0.3, 0.3 + 0.1 * 0.7 / 0.6, 0.3 + 0.4 * 0.7 / 0.6];
        for (m, w) in moved.iter().zip(want) {
            assert!((m - w).abs() < 1e-15, "{moved:?}");
        }
        // Spans near 1e-200: the product of two differences would underflow to 0.
        let mut tiny = [1e-200, 2e-200];
        carry_unneeded(&mut tiny, &[1e-200, 2e-200], &[false, true]);
        assert!(tiny[0] > 0.0 && tiny[0] < tiny[1], "{tiny:?}");
    }

    /// A sweep profile's Bézier pieces join on their own control points, each joint once, the
    /// weights of a piece scaled to meet the one before (the same curve), each span as wide as
    /// keeps the speed through its joint, and a span of 1 after a joint with no speed.
    #[test]
    fn a_profiles_pieces_join_on_their_own_points_at_the_speed_they_meet() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        // Two quarters of the circle r2, the second given with its weights doubled: the joint
        // leaves as it arrives, (-2, 0, 0) s, so both span 1, and the second's weights are halved
        // back to the first's.
        let a = [
            [2.0, 0.0, 0.0, 1.0],
            [2.0, 2.0, 0.0, s],
            [0.0, 2.0, 0.0, 1.0],
        ];
        let b = [
            [0.0, 2.0, 0.0, 2.0],
            [-2.0, 2.0, 0.0, 2.0 * s],
            [-2.0, 0.0, 0.0, 2.0],
        ];
        let c = joined_pieces(&[(2, &a[..]), (2, &b[..])]).unwrap();
        assert_eq!(c.degree, 2);
        assert_eq!(c.knots, [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0]);
        assert_eq!(
            c.points,
            [a[0], a[1], a[2], [-2.0, 2.0, 0.0, s], [-2.0, 0.0, 0.0, 1.0]]
        );
        // Two cubics along x: the first arrives at speed 3 (its last leg 1), the second leaves at
        // 6 (its first leg 2) on a width of 1, so it spans 2.
        let a = [0.0, 1.0, 2.0, 3.0].map(|x| [x, 0.0, 0.0, 1.0]);
        let b = [3.0, 5.0, 7.0, 9.0].map(|x| [x, 0.0, 0.0, 1.0]);
        let c = joined_pieces(&[(3, &a[..]), (3, &b[..])]).unwrap();
        assert_eq!(
            c.knots,
            [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 3.0, 3.0, 3.0, 3.0]
        );
        assert_eq!(c.points, [a[0], a[1], a[2], a[3], b[1], b[2], b[3]]);
        // A cubic with a cusp at its middle, halved there: its halves meet with no speed, and
        // the second spans 1.
        let (l, r) = split(
            &cubic([
                [0.0, 0.0, 0.0],
                [3.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [3.0, 0.0, 0.0],
            ])
            .points,
            0.5,
        );
        let c = joined_pieces(&[(3, &l[..]), (3, &r[..])]).unwrap();
        assert_eq!(
            c.knots,
            [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0]
        );
        // Not Béziers of one degree: refused.
        let line = [[3.0, 0.0, 0.0, 1.0], [9.0, 0.0, 0.0, 1.0]];
        for bad in [
            &[][..],
            &[(3, &a[..]), (1, &line[..])][..],
            &[(3, &a[..]), (2, &b[..])][..],
            &[(0, &line[..1])][..],
        ] {
            assert!(matches!(
                joined_pieces(bad),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    /// A joint that turns a corner ends a run even within one drawn curve (an edge of the loft
    /// there, and none at the other section's inner fit point), and an open section with fewer
    /// runs has its longest run cut in half: the rule the pieces had, now on runs.
    #[test]
    fn corners_cut_runs_and_fewer_runs_are_halved() {
        let l1 = cubic([
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
        ]);
        let l2 = cubic([
            [3.0, 0.0, 0.0],
            [3.0, 1.0, 0.0],
            [3.0, 2.0, 0.0],
            [3.0, 3.0, 0.0],
        ]);
        let corner = RunSection {
            pieces: vec![l1, l2],
            joins: vec![false, true],
        };
        let smooth = RunSection {
            pieces: fit(&[[0.0, 0.0, 4.0], [2.0, 1.0, 4.0], [3.0, 3.0, 4.0]]),
            joins: vec![false, true],
        };
        let runs = loft_runs(&[corner, smooth.clone()], false, true).unwrap();
        assert_eq!(runs[0].len(), 2);
        assert_eq!(runs[1].len(), 2);
        // The first column holds a joined run, so every run of it is on the column's knots.
        assert_eq!(
            (runs[0][0].pieces.clone(), runs[0][0].given),
            (vec![0], None)
        );
        assert_eq!(runs[0][0].curve.knots, runs[1][0].curve.knots);
        assert_eq!(runs[1][0].pieces, vec![0, 1]);
        assert_eq!(runs[1][1].pieces, vec![0, 1]);
        // The halves are the spline's own curve.
        for run in &runs[1] {
            assert!(strays(&smooth, run) < 1e-9);
        }
    }

    /// `D^p C(N/D)` with `N` the identity and `D = 1` is the span at twice its degree, point for
    /// point. From raykholo's #16850 (there `compose(bez, [0, 0.5, 1])`).
    #[test]
    fn composing_with_the_identity_elevates_the_degree() {
        let span: Vec<H> = [
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, 2.0, 1.0],
            [4.0, 0.0, 1.0],
        ]
        .iter()
        .map(|q| [q[0], q[1], q[2], 1.0])
        .collect();
        let out = compose(&span, [0.0, 0.5, 1.0], [1.0; 3]).unwrap();
        assert_eq!(out.len(), 7);
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let (a, b) = (split(&out, t).0, split(&span, t).0);
            assert!(
                point(*a.last().unwrap()).distance(point(*b.last().unwrap())) < 1e-14,
                "{t}"
            );
        }
    }

    /// A circular arc from `a` to `b` about `c` (under 180°), as a rational quadratic.
    fn arc(c: [f64; 3], a: [f64; 3], b: [f64; 3]) -> SectionCurve {
        let v = |p: [f64; 3]| Vec3::new(p[0] - c[0], p[1] - c[1], p[2] - c[2]);
        let (ua, ub) = (v(a), v(b));
        let r = ua.length();
        let w = ((1.0 + ua.dot(ub) / (r * r)) / 2.0).sqrt();
        let mid = ua + ub;
        let apex = mid * (r / w / mid.length());
        SectionCurve {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![
                [a[0], a[1], a[2], 1.0],
                [
                    (c[0] + apex.x) * w,
                    (c[1] + apex.y) * w,
                    (c[2] + apex.z) * w,
                    w,
                ],
                [b[0], b[1], b[2], 1.0],
            ],
        }
    }

    fn line(a: [f64; 3], b: [f64; 3]) -> SectionCurve {
        SectionCurve {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[a[0], a[1], a[2], 1.0], [b[0], b[1], b[2], 1.0]],
        }
    }

    /// A rounded rectangle `w` by `h` with corners of radius `r` on the plane x = `x`, turned by
    /// `rot` in it: four lines and four quarter arcs, each drawn on its own.
    fn rounded_rectangle(x: f64, w: f64, h: f64, r: f64, rot: f64) -> RunSection {
        let (c, s) = (det::cos(rot), det::sin(rot));
        let p = |y: f64, z: f64| [x, c * y - s * z, s * y + c * z];
        let (a, b) = (w / 2.0, h / 2.0);
        let pieces = vec![
            line(p(-a + r, -b), p(a - r, -b)),
            arc(p(a - r, -b + r), p(a - r, -b), p(a, -b + r)),
            line(p(a, -b + r), p(a, b - r)),
            arc(p(a - r, b - r), p(a, b - r), p(a - r, b)),
            line(p(a - r, b), p(-a + r, b)),
            arc(p(-a + r, b - r), p(-a + r, b), p(-a, b - r)),
            line(p(-a, b - r), p(-a, -b + r)),
            arc(p(-a + r, -b + r), p(-a, -b + r), p(-a + r, -b)),
        ];
        RunSection {
            joins: vec![false; pieces.len()],
            pieces,
        }
    }

    /// raykholo's `creased_section` of #16850 as loft pieces: a closed curve of six cubics through
    /// six points of an ellipse with half-axes `a` and `b` on the plane z = `z`, tangent at each
    /// point, the derivative after joint j `ratio(j)` times the one before (on unit spans), each
    /// cubic drawn on its own.
    fn creased_section(a: f64, b: f64, z: f64, ratio: impl Fn(usize) -> f64) -> RunSection {
        let n = 6;
        let angle = |j: usize| std::f64::consts::TAU * (j % n) as f64 / n as f64;
        let pt = |j: usize| Vec3::new(a * det::cos(angle(j)), b * det::sin(angle(j)), z);
        let tangent = |j: usize| {
            let t = Vec3::new(-a * det::sin(angle(j)), b * det::cos(angle(j)), 0.0);
            t * (1.0 / t.length())
        };
        let before = |j: usize| (pt(j) - pt(j + n - 1)).length();
        let after = |j: usize| ratio(j % n) * before(j);
        let h = |v: Vec3| [v.x, v.y, v.z, 1.0];
        let pieces: Vec<SectionCurve> = (0..n)
            .map(|j| SectionCurve {
                degree: 3,
                knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                points: vec![
                    h(pt(j)),
                    h(pt(j) + tangent(j) * (after(j) / 3.0)),
                    h(pt(j + 1) - tangent(j + 1) * (before(j + 1) / 3.0)),
                    h(pt(j + 1)),
                ],
            })
            .collect();
        RunSection {
            joins: vec![false; n],
            pieces,
        }
    }

    /// A clamped curve's homogeneous point and derivative at its start or end.
    fn end_of(c: &SectionCurve, at_end: bool) -> (H, H) {
        let (p, n) = (c.degree, c.points.len());
        let (a, b, span) = if at_end {
            (
                c.points[n - 2],
                c.points[n - 1],
                c.knots[n + p - 1] - c.knots[n - 1],
            )
        } else {
            (c.points[0], c.points[1], c.knots[p + 1] - c.knots[1])
        };
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2], b[3] - a[3]];
        (if at_end { b } else { a }, scaled(d, p as f64 / span))
    }

    /// The worst disagreement between the sections, at every joint of their runs (the seam too
    /// when `closed`), of the speed ratio (relative) and of `w'/w(+) − ratio · w'/w(−)`: the
    /// skin through them is tangent across a joint where both agree.
    fn joint_disagreement(
        runs: &[Vec<SectionRun>],
        loops: &[std::ops::Range<usize>],
        closed: bool,
    ) -> f64 {
        let mut worst = 0.0f64;
        for (l, r) in joints(loops, closed) {
            let per: Vec<(f64, f64)> = runs
                .iter()
                .map(|s| {
                    let side = |c: &SectionCurve, at_end: bool| {
                        let (h, d) = end_of(c, at_end);
                        let p = point(h);
                        (
                            (Vec3::new(d[0], d[1], d[2]) - p * d[3]) * (1.0 / h[3]),
                            d[3] / h[3],
                        )
                    };
                    let ((dl, wl), (dr, wr)) = (side(&s[l].curve, true), side(&s[r].curve, false));
                    let rho = dr.length() / dl.length();
                    (rho, wr - rho * wl)
                })
                .collect();
            for x in &per {
                worst = worst
                    .max((x.0 / per[0].0 - 1.0).abs())
                    .max((x.1 - per[0].1).abs());
            }
        }
        worst
    }

    /// The runs `from..to` as one loop.
    fn one_loop(from: usize, to: usize) -> Vec<std::ops::Range<usize>> {
        std::iter::once(from..to).collect()
    }

    /// The sections' pieces as runs of their own, as given: what the skin took before.
    fn as_given(sections: &[RunSection]) -> Vec<Vec<SectionRun>> {
        sections
            .iter()
            .map(|s| {
                s.pieces
                    .iter()
                    .enumerate()
                    .map(|(i, c)| SectionRun {
                        curve: normalized(c),
                        pieces: vec![i],
                        given: Some(i),
                    })
                    .collect()
            })
            .collect()
    }

    /// The farthest a run's curve strays from the pieces it covers (sampled, each point to its
    /// nearest point of them by golden-section search).
    fn strays(given: &RunSection, run: &SectionRun) -> f64 {
        let mut worst = 0.0f64;
        for i in 0..=64 {
            let q = at(&run.curve, f64::from(i) / 64.0);
            let near = run
                .pieces
                .iter()
                .map(|&k| {
                    let piece = &given.pieces[k];
                    let d = |t: f64| at(piece, t).distance(q);
                    let j = (0..=256)
                        .min_by(|a, b| {
                            d(f64::from(*a) / 256.0).total_cmp(&d(f64::from(*b) / 256.0))
                        })
                        .unwrap();
                    let (mut lo, mut hi) = (
                        (f64::from(j) - 1.0).max(0.0) / 256.0,
                        (f64::from(j) + 1.0).min(256.0) / 256.0,
                    );
                    for _ in 0..100 {
                        let (x, y) = (hi - 0.618 * (hi - lo), lo + 0.618 * (hi - lo));
                        if d(x) < d(y) {
                            hi = y;
                        } else {
                            lo = x;
                        }
                    }
                    d(0.5 * (lo + hi))
                })
                .fold(f64::INFINITY, f64::min);
            worst = worst.max(near);
        }
        worst
    }

    /// Rounded rectangles of corner radii 5, 20 and 2, the last turned in its plane (#17014, the
    /// third part): every joint of a line and an arc, the seam too, is tangent in every section
    /// with its own speed ratio, so the skin creased between the sections. Each run either side
    /// is reparametrised to one ratio, its weights made stationary at the joint (an arc's change
    /// along it; speeds alone leave the skin creased), at twice its degree; every section is still
    /// the same curve. The rectangles' sides need not be parallel for this: with them parallel the
    /// joints are matched too.
    #[test]
    fn rounded_rectangles_of_other_radii_are_made_tangent_across_every_joint() {
        let sections = [
            rounded_rectangle(0.0, 60.0, 40.0, 5.0, 0.0),
            rounded_rectangle(60.0, 50.0, 50.0, 20.0, 0.35),
            rounded_rectangle(120.0, 80.0, 30.0, 2.0, -0.2),
        ];
        assert!(joint_disagreement(&as_given(&sections), &one_loop(0, 8), true) > 0.1);
        let runs = loft_runs(&sections, true, true).unwrap();
        let gap = joint_disagreement(&runs, &one_loop(0, 8), true);
        assert!(gap < 1e-9, "{gap}");
        for (given, runs) in sections.iter().zip(&runs) {
            assert_eq!(runs.len(), 8);
            for run in runs {
                // A line keeps its slopes (the joint takes the ratio that leaves them at 1) and
                // stays as given; an arc goes to twice its degree.
                let piece = &given.pieces[run.pieces[0]];
                if piece.degree == 1 {
                    assert_eq!(
                        (run.given, &run.curve),
                        (run.pieces.first().copied(), &normalized(piece))
                    );
                } else {
                    assert_eq!(run.curve.degree, 4);
                }
                let off = strays(given, run);
                assert!(off < 1e-9, "a section moves {off} mm");
            }
        }
    }

    /// Sections whose speed ratios at their joints differ by 1e-7 already agree within
    /// [`ONE_DERIVATIVE`]: nothing is rebuilt, the output is the input. At 1e-5 the joints are
    /// matched, on breaks the column shares (half a span from each joint), so no two control
    /// points come close, though the sections are nearly alike (where #16850's knots nearly met).
    #[test]
    fn nearly_equal_ratios_are_left_or_matched_on_shared_breaks() {
        let pattern = |d: f64| move |j: usize| 1.0 + d * if j % 2 == 0 { 1.0 } else { -0.5 };
        for (d, matched) in [(1e-7, false), (1e-5, true)] {
            let sections = [
                creased_section(15.0, 10.0, 0.0, pattern(0.0)),
                creased_section(20.0, 12.0, 10.0, pattern(d)),
            ];
            let runs = loft_runs(&sections, true, true).unwrap();
            if !matched {
                assert_eq!(runs, as_given(&sections), "{d}");
                continue;
            }
            assert!(runs.iter().flatten().all(|r| r.curve.degree == 6));
            assert!(joint_disagreement(&runs, &one_loop(0, 6), true) < 1e-9);
            let least = runs
                .iter()
                .flatten()
                .flat_map(|r| {
                    r.curve
                        .points
                        .windows(2)
                        .map(|w| point(w[0]).distance(point(w[1])))
                })
                .fold(f64::INFINITY, f64::min);
            assert!(least > 0.1, "control points {least} mm apart");
        }
    }

    /// Rounded rectangles with a rounded rectangular hole, of other radii in each section: the
    /// outline's runs and the hole's follow one another in one list, but each loop's joints are
    /// its own, its seam included; no joint pairs the outline's end with the hole's start.
    #[test]
    fn a_holes_joints_are_its_own_loops() {
        let holed = |x: f64, r: f64, hr: f64, rot: f64| {
            let (outer, hole) = (
                rounded_rectangle(x, 60.0, 40.0, r, rot),
                rounded_rectangle(x, 30.0, 16.0, hr, -rot),
            );
            RunSection {
                joins: vec![false; 16],
                pieces: outer.pieces.into_iter().chain(hole.pieces).collect(),
            }
        };
        let sections = [holed(0.0, 5.0, 2.0, 0.0), holed(60.0, 15.0, 6.0, 0.3)];
        let loops = [0..8, 8..16];
        assert!(joint_disagreement(&as_given(&sections), &loops, true) > 0.1);
        let runs = loft_runs(&sections, true, true).unwrap();
        assert!(runs.iter().all(|r| r.len() == 16));
        let gap = joint_disagreement(&runs, &loops, true);
        assert!(gap < 1e-9, "{gap}");
    }

    /// A joint whose recomposition the certificate refuses is left creased, and nothing else is:
    /// a conic of middle weight 10 between lines (its `D` would go below zero), then a line, an
    /// arc and a line, of other proportions in each section. The conic stays as given; the arc's
    /// joints are still matched.
    #[test]
    fn a_joint_that_cannot_be_matched_is_left_and_the_others_are_not() {
        let section = |z: f64, a: f64, r: f64, b: f64, big: f64| {
            let p = |x: f64, y: f64| [x, y, z];
            let w = 10.0;
            let conic = SectionCurve {
                degree: 2,
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                points: vec![[0.0, 0.0, z, 1.0], [r * w, 0.0, z * w, w], [r, r, z, 1.0]],
            };
            let pieces = vec![
                line(p(-a, 0.0), p(0.0, 0.0)),
                conic,
                line(p(r, r), p(r, r + b)),
                arc(p(r - big, r + b), p(r, r + b), p(r - big, r + b + big)),
                line(p(r - big, r + b + big), p(r - big - a, r + b + big)),
            ];
            RunSection {
                joins: vec![false; pieces.len()],
                pieces,
            }
        };
        let sections = [
            section(0.0, 10.0, 4.0, 8.0, 5.0),
            section(20.0, 15.0, 6.0, 5.0, 12.0),
            section(40.0, 8.0, 3.0, 12.0, 7.0),
        ];
        let runs = loft_runs(&sections, false, true).unwrap();
        for (given, runs) in sections.iter().zip(&runs) {
            assert_eq!(runs[1].given, Some(1), "the conic is left as given");
            assert_eq!(runs[1].curve, normalized(&given.pieces[1]));
            assert_eq!(runs[3].curve.degree, 4, "the arc is matched");
        }
        let disagreement =
            |l: usize, r: usize| joint_disagreement(&runs, &one_loop(l, r + 1), false);
        assert!(disagreement(2, 4) < 1e-9, "{}", disagreement(2, 4));
    }

    /// #32854: a loft between two exact circles tapering to a tiny tip circle (radius 2e-5)
    /// far from the origin (where `y = -200_000` introduces ~1.5e-6 relative `f64` rounding
    /// between the seam's two tangent legs) keeps both circles as degree-2 runs (`Joint::Kept`)
    /// rather than spuriously degree-doubling them at the seam.
    #[test]
    fn tiny_circle_far_from_origin_is_kept_without_recomposition() {
        let circle = |o: [f64; 3], r: f64| -> RunSection {
            let c = std::f64::consts::FRAC_1_SQRT_2;
            let pts = [
                (1.0, 0.0, 1.0),
                (1.0, 1.0, c),
                (0.0, 1.0, 1.0),
                (-1.0, 1.0, c),
                (-1.0, 0.0, 1.0),
                (-1.0, -1.0, c),
                (0.0, -1.0, 1.0),
                (1.0, -1.0, c),
                (1.0, 0.0, 1.0),
            ];
            let points = pts
                .iter()
                .map(|&(dx, dy, w)| [(o[0] + r * dx) * w, (o[1] + r * dy) * w, o[2] * w, w])
                .collect();
            let knots = vec![
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ];
            RunSection {
                pieces: vec![SectionCurve {
                    degree: 2,
                    knots,
                    points,
                }],
                joins: vec![false],
            }
        };
        for o in [
            [0.0, -200_000.0, 0.0],
            [100_000.0, -200_000.0, 50_000.0],
            [0.0, -400_000.0, 0.0],
        ] {
            let sections = [circle(o, 15.00002), circle([o[0], o[1], o[2] + 20.0], 2e-5)];
            let runs = loft_runs(&sections, true, true).unwrap();
            assert_eq!(runs, as_given(&sections), "origin {o:?}");
        }
    }

    /// A single high-uncertainty section (short legs far from the origin) must not relax the
    /// agreement test between the other sections in a multi-section loft.
    #[test]
    fn uncertain_section_does_not_mask_mismatch_between_other_sections() {
        let two_cubics = |z: f64, l_leg: f64, r_leg: f64| -> RunSection {
            let cubic = |pts: [[f64; 3]; 4]| SectionCurve {
                degree: 3,
                knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                points: pts.into_iter().map(|[x, y, z]| [x, y, z, 1.0]).collect(),
            };
            let left = cubic([
                [-3.0 * l_leg, 0.0, z],
                [-2.0 * l_leg, 0.0, z],
                [-l_leg, 0.0, z],
                [0.0, 0.0, z],
            ]);
            let right = cubic([
                [0.0, 0.0, z],
                [r_leg, 0.0, z],
                [2.0 * r_leg, 0.0, z],
                [3.0 * r_leg, 0.0, z],
            ]);
            RunSection {
                pieces: vec![left, right],
                joins: vec![false, false],
            }
        };
        // Sections 0 and 1 disagree by 1% (rho = 1.0 vs 1.01) at well-conditioned coordinates;
        // section 2 has tiny legs at z = 1e9 (huge rel_err ~ 0.018). The joint must still be
        // matched (not kept), resolving the 1% mismatch.
        let sections = [
            two_cubics(0.0, 10.0, 10.0),
            two_cubics(10.0, 10.0, 10.1),
            two_cubics(1.0e9, 1.0e-4, 1.0e-4),
        ];
        let chains: Vec<Vec<Chain>> = sections
            .iter()
            .map(|s| section_chains(s, false).unwrap().0)
            .collect();
        assert!(
            matches!(joint_kind(&chains, (0, 1)), Joint::Matched(_)),
            "uncertain third section must not hide 1% speed-ratio mismatch"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
