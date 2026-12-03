
    use crate::math::det;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    use super::{band_extent, crossings, JointFrame};
    use crate::develop::plane::{Planar, X};
    use crate::develop::{Panel, Rigid2, Sheet};
    use crate::math::Vec2;
    use crate::prism::profile::{Loop2, Region2, Seg2};

    /// Where a panel's outline lies inside a band across a bend is read off its own curves. The
    /// bend runs along x from the origin, the other panel toward −y, so a band from `line` to
    /// `line + depth` across holds y from −`line` − `depth` to −`line` (and a millionth past
    /// each). The panel is a 93 × 60 rectangle above y = 0 with a bump on its right side: a half
    /// turn of radius 3 round (93, 3), from (93, 0) out through (96, 3) to (93, 6). The band from
    /// −4 to 2 across (y −2..4) holds the bump's furthest point (96, 3): 0 to 96 along. The band
    /// from −6 to −5 (y 5..6) holds the left side at x 0, and the bump from its end (93, 6) to
    /// where it crosses the band's edge a millionth below y = 5: x = 93 + √(9 − (2 − 1e-6)²), √5
    /// (2.2360…) and 9e-7 past 93. Chords 1e-3 inside the arc would read either short.
    #[test]
    fn a_bands_extent_is_read_off_the_outlines_curves() {
        let segs = vec![
            Seg2::Line {
                a: Vec2::ZERO,
                b: Vec2::new(93.0, 0.0),
            },
            Seg2::Arc {
                center: Vec2::new(93.0, 3.0),
                radius: 3.0,
                start: -FRAC_PI_2,
                sweep: PI,
            },
            Seg2::Line {
                a: Vec2::new(93.0, 6.0),
                b: Vec2::new(93.0, 60.0),
            },
            Seg2::Line {
                a: Vec2::new(93.0, 60.0),
                b: Vec2::new(0.0, 60.0),
            },
            Seg2::Line {
                a: Vec2::new(0.0, 60.0),
                b: Vec2::ZERO,
            },
        ];
        let region = Region2 {
            outer: Loop2 { segs },
            holes: Vec::new(),
        };
        let sheet = Sheet {
            panels: vec![Panel {
                region,
                ..Panel::default()
            }],
            ..Sheet::default()
        };
        let frame = JointFrame {
            origin: Vec2::ZERO,
            along: X,
            toward_b: Vec2::new(0.0, -1.0),
        };
        let near = |a: &Option<(f64, f64)>, b: (f64, f64)| {
            a.is_some_and(|a| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12)
        };
        let whole = band_extent(&sheet, 0, &Rigid2::IDENTITY, &frame, -4.0, 6.0);
        assert!(
            whole.as_ref().is_ok_and(|e| near(e, (0.0, 96.0))),
            "{whole:?}"
        );
        let top = band_extent(&sheet, 0, &Rigid2::IDENTITY, &frame, -6.0, 1.0);
        let reach = 93.0 + (9.0 - det::powi(2.0 - 1e-6f64, 2)).sqrt();
        assert!(top.as_ref().is_ok_and(|e| near(e, (0.0, reach))), "{top:?}");
    }

    /// A curve's furthest point along a bend counts where it lies in the band, between its ends.
    /// The panel above with its bump a cubic instead, (93, 0), (97, 2), (97, 4), (93, 6): it is
    /// x = 93 + 12 t (1 − t), y = 6 t, and its rate along x, 12 (1 − 2 t), is zero at t = 1/2, at
    /// (96, 3). The band from −4 to 2 across (y −2..4) reaches 96 there, though the cubic's ends
    /// reach 93 and it leaves the band (t = (4 + 1e-6)/6) at 93 + (8 − 2e-6 − 1e-12)/3, 95.67. The
    /// band from −6 to −5 (y 5..6) leaves (96, 3) out: it reaches where the cubic crosses its edge
    /// a millionth below y = 5, t = (5 − 1e-6)/6, x = 93 + 12 t (1 − t) = 93 + (5 + 4e-6 − 1e-12)/3
    /// (94.666668), past the cubic's end at 93.
    #[test]
    fn a_bands_extent_holds_a_curves_furthest_point_between_its_ends() {
        let segs = vec![
            Seg2::Line {
                a: Vec2::ZERO,
                b: Vec2::new(93.0, 0.0),
            },
            Seg2::Cubic {
                p0: Vec2::new(93.0, 0.0),
                p1: Vec2::new(97.0, 2.0),
                p2: Vec2::new(97.0, 4.0),
                p3: Vec2::new(93.0, 6.0),
            },
            Seg2::Line {
                a: Vec2::new(93.0, 6.0),
                b: Vec2::new(93.0, 60.0),
            },
            Seg2::Line {
                a: Vec2::new(93.0, 60.0),
                b: Vec2::new(0.0, 60.0),
            },
            Seg2::Line {
                a: Vec2::new(0.0, 60.0),
                b: Vec2::ZERO,
            },
        ];
        let region = Region2 {
            outer: Loop2 { segs },
            holes: Vec::new(),
        };
        let sheet = Sheet {
            panels: vec![Panel {
                region,
                ..Panel::default()
            }],
            ..Sheet::default()
        };
        let frame = JointFrame {
            origin: Vec2::ZERO,
            along: X,
            toward_b: Vec2::new(0.0, -1.0),
        };
        let near = |a: &Option<(f64, f64)>, b: (f64, f64), tol: f64| {
            a.is_some_and(|a| (a.0 - b.0).abs() < tol && (a.1 - b.1).abs() < tol)
        };
        let whole = band_extent(&sheet, 0, &Rigid2::IDENTITY, &frame, -4.0, 6.0);
        assert!(
            whole.as_ref().is_ok_and(|e| near(e, (0.0, 96.0), 1e-12)),
            "{whole:?}"
        );
        let top = band_extent(&sheet, 0, &Rigid2::IDENTITY, &frame, -6.0, 1.0);
        let reach = 93.0 + (5.0 + 4e-6 - 1e-12) / 3.0;
        assert!(
            top.as_ref().is_ok_and(|e| near(e, (0.0, reach), 1e-9)),
            "{top:?}"
        );
    }

    /// Two crossings inside one sixteenth of a curve are both found. The parabola from
    /// (0, 0.0008) with control point (0.5, −0.0292) to (1, 0.9408) is x = t,
    /// y = (t − 0.02)(t − 0.04): it dips under y = 0 between x = 0.02 and x = 0.04, both inside its
    /// first sixteenth (t up to 0.0625), whose ends (y = 0.0008 and 0.00095625) are both above the
    /// line, so a chord there crossed nothing. The line y = 0 from (−1, 0) to (2, 0) meets it at
    /// both, x + 1 thirds along: 0.34 and 0.3466…. The same line as a cubic (its control points
    /// evenly along it, so the same parameter) is a curve, and meets it at both too.
    #[test]
    fn two_crossings_in_one_sixteenth_of_a_curve_are_both_found() {
        let dip = Seg2::Conic {
            a: Vec2::new(0.0, 0.0008),
            apex: Vec2::new(0.5, -0.0292),
            b: Vec2::new(1.0, 0.9408),
            w: 1.0,
        };
        let line = Seg2::Line {
            a: Vec2::new(-1.0, 0.0),
            b: Vec2::new(2.0, 0.0),
        };
        let straight = Seg2::Cubic {
            p0: Vec2::new(-1.0, 0.0),
            p1: Vec2::ZERO,
            p2: Vec2::new(1.0, 0.0),
            p3: Vec2::new(2.0, 0.0),
        };
        for across in [line, straight] {
            let mut found = crossings(&[across], &[dip]);
            found.sort_by(|p, q| p.4.x.total_cmp(&q.4.x));
            assert_eq!(found.len(), 2, "{across:?}: {found:?}");
            for (c, x) in found.iter().zip([0.02, 0.04]) {
                assert!(c.4.dist(Vec2::new(x, 0.0)) < 1e-12, "{across:?}: {found:?}");
                assert!(
                    (c.1 - (x + 1.0) / 3.0).abs() < 1e-12 && (c.3 - x).abs() < 1e-12,
                    "{across:?}: {found:?}"
                );
            }
        }
    }

    /// Two whole circles of radius 1 about (0, 0) and (1, 0), each from its own 0°, cross at
    /// (1/2, ±√3/2): 60° and 300° round the first, a sixth and five sixths of the way, and 120°
    /// and 240° round the second, a third and two thirds of the way.
    #[test]
    fn two_circles_cross_where_they_should_on_each() {
        let a = Seg2::Arc {
            center: Vec2::ZERO,
            radius: 1.0,
            start: 0.0,
            sweep: TAU,
        };
        let b = Seg2::Arc {
            center: Vec2::new(1.0, 0.0),
            radius: 1.0,
            start: 0.0,
            sweep: TAU,
        };
        let mut found = crossings(&[a], &[b]);
        found.sort_by(|p, q| q.4.y.total_cmp(&p.4.y));
        let h = 3f64.sqrt() / 2.0;
        assert_eq!(found.len(), 2, "{found:?}");
        for (c, (u, v, x)) in found.iter().zip([
            (1.0 / 6.0, 1.0 / 3.0, Vec2::new(0.5, h)),
            (5.0 / 6.0, 2.0 / 3.0, Vec2::new(0.5, -h)),
        ]) {
            assert!(
                (c.1 - u).abs() < 1e-12 && (c.3 - v).abs() < 1e-12 && c.4.dist(x) < 1e-12,
                "{found:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
