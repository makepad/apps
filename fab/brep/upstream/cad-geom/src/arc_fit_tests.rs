
    use super::*;
    use crate::det::{asin, cos, sin};

    /// A right angle sets back one radius (tan 45°), 60° a third of √3, 120° √3; straight on
    /// and an anchor on its neighbour give none, a fold-back an infinite setback.
    #[test]
    fn a_corner_sets_back_tan_half_its_turn() {
        let o = v(0.0, 0.0, 0.0);
        let at = v(10.0, 0.0, 0.0);
        let right = corner_setback(o, at, v(10.0, 5.0, 0.0)).unwrap();
        assert!((right - 1.0).abs() < 1e-15, "{right}");
        let sixty = corner_setback(o, at, at + v(0.5, 0.75f64.sqrt(), 0.0)).unwrap();
        assert!((sixty - 3.0f64.sqrt() / 3.0).abs() < 1e-15, "{sixty}");
        let wide = corner_setback(o, at, at + v(-0.5, 0.75f64.sqrt(), 0.0)).unwrap();
        assert!((wide - 3.0f64.sqrt()).abs() < 1e-14, "{wide}");
        assert_eq!(corner_setback(o, at, v(20.0, 0.0, 0.0)), None);
        assert_eq!(corner_setback(o, at, at), None);
        assert_eq!(corner_setback(o, at, v(5.0, 0.0, 0.0)), Some(f64::INFINITY));
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).len() < 1e-9
    }

    /// Each biarc starts at its point along its direction, ends at the next along that one, and
    /// its two spans meet tangent: checked by the spans' own ends and tangents.
    #[test]
    fn a_biarc_joins_tangent_and_ends_where_and_as_asked() {
        let s = 0.5f64.sqrt();
        let cases = [
            (
                v(0.0, 0.0, 0.0),
                v(1.0, 0.0, 0.0),
                v(10.0, 4.0, 1.0),
                v(s, s, 0.0),
            ),
            (
                v(10.0, 4.0, 1.0),
                v(s, s, 0.0),
                v(12.0, 15.0, -3.0),
                v(0.0, 1.0, 0.0),
            ),
            (
                v(12.0, 15.0, -3.0),
                v(0.0, 1.0, 0.0),
                v(0.0, 20.0, 0.0),
                v(-1.0, 0.0, 0.0),
            ),
            // Alike directions across the chord: an S.
            (
                v(0.0, 0.0, 0.0),
                v(0.0, 1.0, 0.0),
                v(10.0, 0.0, 0.0),
                v(0.0, 1.0, 0.0),
            ),
        ];
        for (p0, t0, p1, t1) in cases {
            let [first, second] = biarc(p0, t0, p1, t1).unwrap();
            let (leaving, _) = first.tangents().unwrap();
            let (_, at_joint) = first.tangents().unwrap();
            let (from_joint, arriving) = second.tangents().unwrap();
            assert!(close(first.start(), p0) && close(leaving, t0), "{first:?}");
            assert!(
                close(first.end(), second.start()) && close(at_joint, from_joint),
                "{first:?} {second:?}"
            );
            assert!(close(second.end(), p1) && close(arriving, t1), "{second:?}");
        }
    }

    /// Points on one circle, each along it: every arc of their biarcs lies on that circle.
    #[test]
    fn biarcs_through_points_on_a_circle_are_that_circle() {
        let z = v(0.0, 0.0, 1.0);
        let on = |angle: f64| {
            PathSpan::Arc {
                a: v(7.0, 0.0, 0.0),
                center: Vec3::ZERO,
                axis: z,
                angle,
            }
            .along(1.0)
            .unwrap()
        };
        for (from, to) in [(0.0, 0.7), (0.7, 1.5), (1.5, 2.6)] {
            let ((p0, t0), (p1, t1)) = (on(from), on(to));
            for span in biarc(p0, t0, p1, t1).unwrap() {
                let PathSpan::Arc { a, center, .. } = span else {
                    panic!("{span:?}")
                };
                assert!(
                    ((a - center).len() - 7.0).abs() < 1e-9 && center.len() < 1e-9,
                    "{span:?}"
                );
            }
        }
    }

    /// Straight ahead is two lines; alike directions leading back, or coincident points, have
    /// no biarc; a point straight behind is a line.
    #[test]
    fn straight_backward_and_coincident_cases() {
        let (o, e, x) = (Vec3::ZERO, v(10.0, 0.0, 0.0), v(1.0, 0.0, 0.0));
        let half = v(5.0, 0.0, 0.0);
        assert_eq!(
            biarc(o, x, e, x),
            Some([
                PathSpan::Line { a: o, b: half },
                PathSpan::Line { a: half, b: e }
            ])
        );
        assert_eq!(biarc(o, x * -1.0, e, x * -1.0), None);
        assert_eq!(biarc(o, x, o, x), None);
        assert_eq!(biarc(o, x, v(f64::NAN, 0.0, 0.0), x), None);
        assert_eq!(arc_leaving(e, x, o), PathSpan::Line { a: e, b: o });
        // A quarter circle: leaving along x, through (5, 5) from the origin.
        let PathSpan::Arc {
            center,
            axis,
            angle,
            ..
        } = arc_leaving(o, x, v(5.0, 5.0, 0.0))
        else {
            panic!()
        };
        assert!(
            close(center, v(0.0, 5.0, 0.0)) && close(axis, v(0.0, 0.0, 1.0)),
            "{center:?} {axis:?}"
        );
        assert!(
            (angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12,
            "{angle}"
        );
    }

    /// When the joint collapses onto an endpoint — collinear opposing tangents along the chord
    /// (both head-on and tail-on), near-collinear opposing tangents, or orthogonal tangents
    /// whose equal-tangent joint falls on an endpoint — `biarc` returns `None` instead of a
    /// zero-length line with a reversed tangent. Non-collinear opposing tangents (a semicircle)
    /// still build a valid tangent-continuous biarc.
    #[test]
    fn biarc_refuses_collapsed_joint_and_keeps_semicircle() {
        let o = Vec3::ZERO;
        let e = v(10.0, 0.0, 0.0);
        let x = v(1.0, 0.0, 0.0);
        let y = v(0.0, 1.0, 0.0);

        // Collinear anti-parallel tangents: joint collapses onto p1 or p0.
        assert_eq!(biarc(o, x, e, x * -1.0), None);
        assert_eq!(biarc(o, x * -1.0, e, x), None);

        // Near-collinear anti-parallel tangents within the collapse tolerance.
        let nearly_neg_x = v(-1.0, 1e-12, 0.0).normalized().unwrap();
        assert_eq!(biarc(o, x, e, nearly_neg_x), None);
        assert_eq!(biarc(o, nearly_neg_x, e, x), None);

        // Non-antiparallel tangents whose equal-tangent joint still collapses onto p0 or p1.
        assert_eq!(biarc(o, y, v(10.0, -10.0, 0.0), x), None);
        assert_eq!(biarc(o, y, v(-10.0, 10.0, 0.0), x), None);

        // Control: perpendicular anti-parallel tangents form a valid semicircle biarc.
        let [first, second] = biarc(o, y, e, y * -1.0).unwrap();
        let (leaving, at_joint) = first.tangents().unwrap();
        let (from_joint, arriving) = second.tangents().unwrap();
        assert!(close(first.start(), o) && close(leaving, y), "{first:?}");
        assert!(
            close(first.end(), second.start()) && close(at_joint, from_joint),
            "{first:?} {second:?}"
        );
        assert!(
            close(second.end(), e) && close(arriving, y * -1.0),
            "{second:?}"
        );
    }

    /// The cubic that leaves and arrives as the helix of radius `r` and `pitch` about z does at
    /// `from` and `to` (radians).
    fn helix(r: f64, pitch: f64, from: f64, to: f64) -> SpaceBezier {
        let rise = pitch / std::f64::consts::TAU;
        let at = |s: f64| v(r * cos(s), r * sin(s), rise * s);
        let way = |s: f64| v(-r * sin(s), r * cos(s), rise);
        let third = (to - from) / 3.0;
        SpaceBezier::cubic([
            at(from),
            at(from) + way(from) * third,
            at(to) - way(to) * third,
            at(to),
        ])
        .unwrap()
    }

    /// How far `p` is from the nearest of `points`' chords.
    fn off(points: &[Vec3], p: Vec3) -> f64 {
        points
            .windows(2)
            .map(|w| p.dist_to_segment(w[0], w[1]))
            .fold(f64::INFINITY, f64::min)
    }

    /// A helix's turn, a twisted cubic, a rational quintic and a cubic with a doubled control point
    /// are each followed by arcs end to end, tangent, from the curve's start to its end, and
    /// within the tolerance both ways: here by dense samples, which the proof does not use. Ten
    /// times closer takes more pieces, about the cube root of ten times as many.
    #[test]
    fn a_curve_in_space_is_followed_by_tangent_arcs_both_ways() {
        let h = |x: f64, y: f64, z: f64, w: f64| HPoint::weighted(v(x, y, z), w);
        let rational = SpaceBezier::new(&[
            h(0.0, 0.0, 0.0, 1.0),
            h(20.0, 5.0, 0.0, 2.0),
            h(40.0, 40.0, 10.0, 0.7),
            h(60.0, 40.0, 30.0, 1.5),
            h(80.0, 10.0, 40.0, 1.0),
            h(120.0, 0.0, 30.0, 0.5),
        ])
        .unwrap();
        let twisted = |p1: Vec3| {
            let ends = (v(0.0, 0.0, 0.0), v(60.0, 0.0, 0.0));
            SpaceBezier::cubic([ends.0, p1, v(40.0, -20.0, 30.0), ends.1]).unwrap()
        };
        let curves = [
            helix(50.0, 80.0, 0.0, 1.5),
            twisted(v(20.0, 20.0, 10.0)),
            twisted(Vec3::ZERO),
            rational,
        ];
        for span in curves {
            let mut counts = Vec::new();
            for tol in [1e-2, 1e-3] {
                let pieces = fit_arcs(&span, tol).unwrap();
                counts.push(pieces.len());
                assert!(close(pieces[0].start(), span.start()), "{pieces:?}");
                assert!(close(pieces[pieces.len() - 1].end(), span.end()));
                for pair in pieces.windows(2) {
                    let (ends, starts) =
                        (pair[0].tangents().unwrap().1, pair[1].tangents().unwrap().0);
                    assert!(close(pair[0].end(), pair[1].start()), "{pair:?}");
                    assert!(ends.dist(starts) < 1e-6, "{ends:?} {starts:?}");
                }
                let curve: Vec<Vec3> = (0..=20_000)
                    .map(|i| span.point(f64::from(i) / 20_000.0).unwrap())
                    .collect();
                let mut arcs = vec![span.start()];
                for piece in &pieces {
                    arcs.extend((1..=400).map(|i| piece.along(f64::from(i) / 400.0).unwrap().0));
                }
                // (a hundredth of the tolerance for the chords between the samples)
                for p in arcs.iter().step_by(41) {
                    assert!(off(&curve, *p) <= 1.01 * tol, "{p:?} off the curve");
                }
                for p in curve.iter().step_by(97) {
                    assert!(off(&arcs, *p) <= 1.01 * tol, "{p:?} off the arcs");
                }
            }
            assert!(
                counts[1] > counts[0] && counts[1] < 5 * counts[0],
                "{counts:?}"
            );
        }
    }

    /// The rational quadratic that is a quarter circle of radius 50 in a tilted plane is followed
    /// by arcs of that circle; a straight cubic by one line.
    #[test]
    fn a_circle_and_a_line_are_followed_by_themselves() {
        let (x, y) = (v(0.6, 0.0, 0.8), v(0.0, 1.0, 0.0));
        let at = |a: f64, b: f64, w: f64| HPoint::weighted(x * a + y * b, w);
        let quarter = SpaceBezier::new(&[
            at(50.0, 0.0, 1.0),
            at(50.0, 50.0, std::f64::consts::FRAC_1_SQRT_2),
            at(0.0, 50.0, 1.0),
        ])
        .unwrap();
        let mut turned = 0.0;
        for piece in fit_arcs(&quarter, 1e-3).unwrap() {
            let PathSpan::Arc {
                a, center, angle, ..
            } = piece
            else {
                panic!("{piece:?}")
            };
            assert!(center.len() < 1e-9 && (a.len() - 50.0).abs() < 1e-9);
            turned += angle;
        }
        assert!((turned - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        let (a, b) = (v(1.0, 2.0, 3.0), v(10.0, -7.0, 21.0));
        let straight = SpaceBezier::cubic([a, a.lerp(b, 0.2), a.lerp(b, 0.7), b]).unwrap();
        let line = fit_arcs(&straight, 1e-3).unwrap();
        assert!(
            matches!(line[..], [PathSpan::Line { a: p, b: q }] if p == a && q == b),
            "{line:?}"
        );
    }

    /// The proof refuses an arc that does not follow the curve: bulged by twice the tolerance,
    /// turned out of the curve's plane about its chord, run on past the curve's end or stopped short of
    /// it, and one turning the other way; it takes the arc itself, and one off by half the tolerance.
    /// A line is refused for a curve that lies on it but turns back on the way.
    #[test]
    fn the_proof_refuses_an_arc_that_is_off() {
        let tol = 1e-3;
        let z = v(0.0, 0.0, 1.0);
        // A 0.4 rad arc of radius 50 as a rational quadratic, and the arcs through its ends whose
        // middle is `bulge` further out, their plane turned by `tilt` about the chord.
        let half = 0.2f64;
        let on = |s: f64, r: f64| v(r * cos(s), r * sin(s), 0.0);
        let (from, to) = (on(-half, 50.0), on(half, 50.0));
        let curve = [
            HPoint::weighted(from, 1.0),
            HPoint::weighted(v(50.0 / cos(half), 0.0, 0.0), cos(half)),
            HPoint::weighted(to, 1.0),
        ];
        let arc = |bulge: f64, tilt: f64| {
            let sagitta = 50.0 * (1.0 - cos(half)) + bulge;
            let reach = 50.0 * sin(half);
            let radius = (reach * reach + sagitta * sagitta) / (2.0 * sagitta);
            let out = v(cos(tilt), 0.0, sin(tilt));
            let middle = (from + to) * 0.5;
            PathSpan::Arc {
                a: from,
                center: middle + out * (sagitta - radius),
                axis: v(-sin(tilt), 0.0, cos(tilt)),
                angle: 2.0 * asin(reach / radius),
            }
        };
        assert!(follows(&curve, &arc(0.0, 0.0), tol), "the arc itself");
        assert!(follows(&curve, &arc(0.5 * tol, 0.0), tol), "half off");
        assert!(!follows(&curve, &arc(2.0 * tol, 0.0), tol), "bulged");
        assert!(!follows(&curve, &arc(-2.0 * tol, 0.0), tol), "flattened");
        // Its middle stands 0.997 out from its chord: 5e-4 of that is half the tolerance.
        assert!(follows(&curve, &arc(0.0, 5e-4), tol), "tilted a little");
        assert!(!follows(&curve, &arc(0.0, 3e-3), tol), "tilted");
        let turned = |angle: f64| PathSpan::Arc {
            a: from,
            center: Vec3::ZERO,
            axis: z,
            angle,
        };
        assert!(!follows(&curve, &turned(0.41), tol), "past its end");
        assert!(!follows(&curve, &turned(0.39), tol), "short of its end");
        let other = PathSpan::Arc {
            a: from,
            center: Vec3::ZERO,
            axis: z * -1.0,
            angle: 0.4,
        };
        assert!(!follows(&curve, &other, tol), "the other way round");
        let back = [0.0, 20.0, -10.0, 10.0].map(|x| HPoint::weighted(v(x, 0.0, 0.0), 1.0));
        let line = PathSpan::Line {
            a: Vec3::ZERO,
            b: v(10.0, 0.0, 0.0),
        };
        assert!(!follows(&back, &line, tol), "turning back");
        let on = [0.0, 2.0, 3.0, 10.0].map(|x| HPoint::weighted(v(x, 0.0, 0.0), 1.0));
        assert!(follows(&on, &line, tol), "running on");
    }

    /// A tolerance of none, and a span of no length, have no fit; a curve with a cusp is followed up
    /// to it and back.
    #[test]
    fn a_cusp_is_followed_and_nothing_is_refused() {
        let span = helix(50.0, 80.0, 0.0, 1.5);
        for tol in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(fit_arcs(&span, tol), None);
        }
        let point = SpaceBezier::cubic([v(1.0, 2.0, 3.0); 4]).unwrap();
        assert_eq!(fit_arcs(&point, 1e-3), None);
        // x = t^2, y = t^3 on -1..1, a cusp at its middle: controls from its polar form.
        let cusp = SpaceBezier::cubic([
            v(10.0, -10.0, 0.0),
            v(-10.0 / 3.0, 10.0, 0.0),
            v(-10.0 / 3.0, -10.0, 0.0),
            v(10.0, 10.0, 0.0),
        ])
        .unwrap();
        let pieces = fit_arcs(&cusp, 1e-3).unwrap();
        assert!(close(pieces[0].start(), cusp.start()));
        assert!(close(pieces[pieces.len() - 1].end(), cusp.end()));
        let nearest = pieces.iter().map(|p| p.end().len()).fold(1.0, f64::min);
        assert!(nearest < 1e-3, "{nearest} from the cusp");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
