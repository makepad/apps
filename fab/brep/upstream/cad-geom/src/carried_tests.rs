
    use super::*;
    use crate::det::{cos, sin};
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A right triangle of legs 6, its corner on the path.
    const SECTION: [Vec2; 3] = [
        Vec2::new(0.0, 0.0),
        Vec2::new(6.0, 0.0),
        Vec2::new(0.0, 6.0),
    ];
    const SQUARE: [PathEnd; 2] = [PathEnd::Square; 2];

    /// Every station of `got`, a station where two stretches meet once.
    fn all(got: &Stations) -> Vec<Station> {
        let mut out: Vec<Station> = Vec::new();
        for stretch in &got.stretches {
            let from = usize::from(!out.is_empty());
            out.extend(stretch.iter().skip(from).copied());
        }
        out
    }

    /// The rail's point at `s`, by de Boor's rule on its span's Bezier form.
    fn on_rail(at: &[Station], q: Vec2, s: f64) -> Vec3 {
        let i = at
            .windows(2)
            .position(|w| s <= w[1].s)
            .unwrap_or(at.len() - 2);
        let controls = rail(at, q);
        let (a, b) = (&at[i], &at[i + 1]);
        let (p1, p2) = (controls[2 * i + 1], controls[2 * i + 2]);
        let u = (s - a.s) / (b.s - a.s);
        let w = 1.0 - u;
        a.point(q) * (w * w * w)
            + p1 * (3.0 * u * w * w)
            + p2 * (3.0 * u * u * w)
            + b.point(q) * (u * u * u)
    }

    /// Round a quarter of a circle of radius 50 every rail is its own circle about the arc's axis,
    /// at its own height, within the tolerance, through few stations; and its knots and controls are
    /// a cubic's that is C1 at each of them.
    #[test]
    fn round_an_arc_each_rail_is_its_circle() {
        let arc = PathSpan::Arc {
            a: v(50.0, 0.0, 0.0),
            center: Vec3::ZERO,
            axis: v(0.0, 0.0, 1.0),
            angle: FRAC_PI_2,
        };
        // The section's x toward the centre, its y up.
        let got = stations(
            &[arc],
            v(-1.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            &SECTION,
            5e-3,
            SQUARE,
        )
        .unwrap();
        let at = all(&got);
        assert!(!got.closed && got.stretches.len() == 1 && at.len() <= 7);
        let knots = rail_knots(&at);
        let length = 25.0 * PI;
        for q in SECTION {
            assert_eq!(knots.len(), rail(&at, q).len() + 4);
            for i in 0..=1000 {
                let p = on_rail(&at, q, length * f64::from(i) / 1000.0);
                let radius = crate::det::hypot(p.x, p.y);
                assert!((radius - (50.0 - q.x)).abs() <= 5e-3 && (p.z - q.y).abs() < 1e-9);
            }
        }
    }

    /// A line and an arc joined tangent are one rail too, though the bend jumps between them; a
    /// corner, and a section that reaches the arc's axis, are refused.
    #[test]
    fn a_line_runs_on_into_an_arc() {
        let line = PathSpan::Line {
            a: v(-40.0, 0.0, 0.0),
            b: Vec3::ZERO,
        };
        let arc = |radius: f64| PathSpan::Arc {
            a: Vec3::ZERO,
            center: v(0.0, radius, 0.0),
            axis: v(0.0, 0.0, 1.0),
            angle: FRAC_PI_2,
        };
        let (x, y) = (v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0));
        let at = all(&stations(&[line, arc(20.0)], x, y, &SECTION, 1e-3, SQUARE).unwrap());
        let q = SECTION[1];
        for i in 0..=2000 {
            let p = on_rail(&at, q, (40.0 + 10.0 * PI) * f64::from(i) / 2000.0);
            // Six from the line, or fourteen from the arc's axis.
            let off = if p.x < 0.0 {
                p.y - 6.0
            } else {
                crate::det::hypot(p.x, p.y - 20.0) - 14.0
            };
            assert!(off.abs() <= 1.2e-3, "{p:?} is {off} off");
        }
        // On into another line, wherever a station falls beside the joint, tolerance by tolerance.
        let on = PathSpan::Line {
            a: v(20.0, 20.0, 0.0),
            b: v(20.0, 70.0, 0.0),
        };
        // The rail keeps to the tolerance all along, between the samples too, however long the lines.
        for (far, tol) in [
            (40.0, 1e-2),
            (40.0, 5e-3),
            (40.0, 1e-3),
            (600.0, 1e-2),
            (600.0, 1e-3),
        ] {
            let line = PathSpan::Line {
                a: v(-far, 0.0, 0.0),
                b: Vec3::ZERO,
            };
            let at = all(&stations(&[line, arc(20.0), on], x, y, &SECTION, tol, SQUARE).unwrap());
            assert!(at.len() < 40, "{far} {tol}: {}", at.len());
            for i in 0..=40_000 {
                let s = (far + 10.0 * PI + 50.0) * f64::from(i) / 40_000.0;
                let p = on_rail(&at, q, s);
                let off = if p.x < 0.0 {
                    p.y - 6.0
                } else if p.y < 20.0 {
                    crate::det::hypot(p.x, p.y - 20.0) - 14.0
                } else {
                    p.x - 14.0
                };
                assert!(off.abs() <= tol, "{far} {tol}: {p:?} is {off} off");
            }
        }
        assert!(stations(&[line, arc(20.0)], x, y, &SECTION, 1e-5, SQUARE).is_none());
        assert!(stations(&[line, arc(5.0)], x, y, &SECTION, 1e-3, SQUARE).is_none());
        let aside = PathSpan::Line {
            a: Vec3::ZERO,
            b: v(0.0, 10.0, 0.0),
        };
        assert!(stations(&[line, aside], x, y, &SECTION, 1e-3, SQUARE).is_none());
    }

    /// Round a closed path the last station is the first again: round a circle as it is, and round a
    /// closed path that leaves its plane with the section's turn taken back along it.
    #[test]
    fn a_closed_path_s_ends_match() {
        let circle = |axis: Vec3, a: Vec3, center: Vec3, angle: f64| PathSpan::Arc {
            a,
            center,
            axis,
            angle,
        };
        let whole = circle(v(0.0, 0.0, 1.0), v(50.0, 0.0, 0.0), Vec3::ZERO, TAU);
        let (x, y) = (v(-1.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let round = stations(&[whole], x, y, &SECTION, 5e-3, SQUARE).unwrap();
        assert!(round.closed && round.stretches.len() == 2);
        assert!(round.stretches[0][0].twist.abs() < 1e-12);
        let ends = [PathEnd::Taper(5.0), PathEnd::Square];
        assert!(stations(&[whole], x, y, &SECTION, 5e-3, ends).is_none());
        // Points on a wavy ring, followed by biarcs along it.
        let at = |s: f64| {
            v(
                60.0 * cos(s),
                60.0 * sin(s),
                12.0 * sin(2.0 * s) + 5.0 * cos(3.0 * s),
            )
        };
        let way = |s: f64| {
            let z = 24.0 * cos(2.0 * s) - 15.0 * sin(3.0 * s);
            v(-60.0 * sin(s), 60.0 * cos(s), z).normalized().unwrap()
        };
        let mut path = Vec::new();
        for i in 0..48 {
            let (a, b) = (
                f64::from(i) * TAU / 48.0,
                f64::from((i + 1) % 48) * TAU / 48.0,
            );
            path.extend(crate::arc_fit::biarc(at(a), way(a), at(b), way(b)).unwrap());
        }
        let y = way(0.0).cross(v(-1.0, 0.0, 0.0)).normalized().unwrap();
        let x = y.cross(way(0.0));
        let wavy = stations(&path, x, y, &SECTION, 5e-3, SQUARE).unwrap();
        let at = all(&wavy);
        let (first, last) = (at[0], at[at.len() - 1]);
        assert!(wavy.closed && first.twist.abs() > 1e-6 && at.len() < path.len());
        for q in SECTION {
            assert!(first.point(q).dist(last.point(q)) < 1e-9);
            assert!(first.speed(q).dist(last.speed(q)) < 1e-9);
        }
        for p in &at {
            assert!(p.x.cross(p.y).dist(p.along) < 1e-6, "square to the path");
        }
    }

    /// Straight down to the path over 8 and rounded over 6, along a line and an arc: the section's
    /// size is the end's own all along, its crease where the straight end starts is a joint of two
    /// stretches, and the rounded one runs on smoothly. Ends longer than the path are refused.
    #[test]
    fn the_ends_shrink_to_the_path() {
        let path = [
            PathSpan::Line {
                a: v(-40.0, 0.0, 0.0),
                b: Vec3::ZERO,
            },
            PathSpan::Arc {
                a: Vec3::ZERO,
                center: v(0.0, 20.0, 0.0),
                axis: v(0.0, 0.0, 1.0),
                angle: FRAC_PI_2,
            },
        ];
        let (x, y) = (v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0));
        let length = 40.0 + 10.0 * PI;
        let ends = [PathEnd::Taper(8.0), PathEnd::Round(6.0)];
        let got = stations(&path, x, y, &SECTION, 1e-3, ends).unwrap();
        assert_eq!(got.stretches.len(), 2);
        assert!((got.stretches[1][0].s - 8.0).abs() < 1e-9);
        // The rail that stands up from the path by the section's height: its z is 6 times the size.
        for stretch in &got.stretches {
            let (from, to) = (stretch[0].s, stretch[stretch.len() - 1].s);
            for i in 0..=2000 {
                let s = from + (to - from) * f64::from(i) / 2000.0;
                let d = length - s;
                let wide = 1.0 - TIP * TIP;
                let size = if s < 8.0 {
                    TIP + (1.0 - TIP) * s / 8.0
                } else if d < 6.0 {
                    (1.0 - wide * (1.0 - d / 6.0) * (1.0 - d / 6.0)).sqrt()
                } else {
                    1.0
                };
                let p = on_rail(stretch, SECTION[2], s);
                assert!((p.z - 6.0 * size).abs() <= 2e-3, "{s}: {} for {size}", p.z);
            }
        }
        let too_long = [PathEnd::Taper(40.0), PathEnd::Round(40.0)];
        assert!(stations(&path, x, y, &SECTION, 1e-3, too_long).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
