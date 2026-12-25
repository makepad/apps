
    use super::*;
    use crate::eval::geometry::Frame;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn line(a: [f64; 3], b: [f64; 3]) -> (Curve, [f64; 2]) {
        (Curve::Line { start: a, end: b }, [0.0, 1.0])
    }

    fn arc(c: [f64; 3], x: [f64; 3], y: [f64; 3], r: f64, from: f64, to: f64) -> (Curve, [f64; 2]) {
        (
            Curve::Circle {
                frame: Frame {
                    origin: c,
                    x_axis: x,
                    y_axis: y,
                },
                radius: r,
            },
            [from, to],
        )
    }

    /// A hairpin: up a line, round a half circle of radius `bend`, back down a line.
    fn hairpin(bend: f64) -> Vec<(Curve, [f64; 2])> {
        vec![
            line([bend, -10.0, 0.0], [bend, 0.0, 0.0]),
            arc([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], bend, 0.0, PI),
            line([-bend, 0.0, 0.0], [-bend, -10.0, 0.0]),
        ]
    }

    #[test]
    fn a_straight_path_is_clear() {
        let c = canal_clear(&[line([0.0; 3], [10.0, 0.0, 0.0])], 3.0, 1e-7).unwrap();
        assert_eq!(c.curvature, 0.0);
    }

    /// A hairpin of bend radius 1.2 r: its legs are 2.4 r apart and its turn wider than the
    /// ball, so its canal is embedded; one of 0.9 r folds; legs closer than 2r would need a
    /// bend under r, so a hairpin that comes back is the one made of a wide turn and closing
    /// legs (below).
    #[test]
    fn a_hairpin_wider_than_the_ball_is_clear_and_a_tighter_one_folds() {
        let c = canal_clear(&hairpin(1.2), 1.0, 1e-7).unwrap();
        assert!(c.curvature < 1.0, "{c:?}");
        assert_eq!(canal_clear(&hairpin(0.9), 1.0, 1e-7), Err(Refusal::Bends));
    }

    /// Nearly a whole turn of a circle of radius 5 brings its end within 2r of its start, but
    /// its discs never meet (their planes cross on the circle's axis, 5 from either): only its
    /// end balls overlap, which the union of the pieces takes. More than a whole turn runs back
    /// over itself, its discs the same discs.
    #[test]
    fn a_path_back_over_itself_is_refused_and_one_that_only_nears_its_start_is_not() {
        let r = 1.0;
        let circle = |turn: f64| {
            vec![arc(
                [0.0; 3],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                5.0,
                0.0,
                turn,
            )]
        };
        assert!(canal_clear(&circle(1.9 * PI), r, 1e-7).is_ok());
        assert_eq!(
            canal_clear(&circle(2.2 * PI), r, 1e-7),
            Err(Refusal::ComesBack)
        );
        // a hairpin whose return leg bends back in across its outgoing one
        let path = vec![
            line([1.2, -10.0, 0.0], [1.2, 0.0, 0.0]),
            arc([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 1.2, 0.0, PI),
            line([-1.2, 0.0, 0.0], [-1.2, -3.0, 0.0]),
            arc(
                [0.0, -3.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, -1.0, 0.0],
                1.2,
                0.0,
                FRAC_PI_2,
            ),
            line([0.0, -4.2, 0.0], [5.0, -4.2, 0.0]),
        ];
        // refused, never built; which name it gets (comes back, or not proved clear) depends on
        // where the halving first settles
        let crossing = canal_clear(&path, r, 1e-7);
        assert!(
            matches!(crossing, Err(Refusal::ComesBack | Refusal::Unproved)),
            "{crossing:?}"
        );
    }

    /// A quarter arc of radius 10 as a rational quadratic (as a sketch hands it over), between
    /// two lines tangent to it: its first enclosure is too wide to bound its speed away from
    /// nought (its weights swing), so it is halved until it is, and the path is clear for a ball
    /// of radius 2.
    #[test]
    fn a_rational_quarter_arc_between_lines_is_clear() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let quarter = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [30.0, 10.0, 10.0, 1.0],
                [40.0 * w, 10.0 * w, 10.0 * w, w],
                [40.0, 20.0, 10.0, 1.0],
            ],
        };
        let path = vec![
            line([10.0, 10.0, 10.0], [30.0, 10.0, 10.0]),
            (quarter, [0.0, 1.0]),
            line([40.0, 20.0, 10.0], [40.0, 30.0, 10.0]),
        ];
        let c = canal_clear(&path, 2.0, 2e-5).unwrap();
        assert!(c.curvature * 2.0 < 1.0, "{c:?}");
    }

    /// A helix-like spline whose turns are 1.5 r apart comes back; 3 r apart is clear.
    #[test]
    fn coil_turns_closer_than_the_diameter_are_refused() {
        let coil = |pitch: f64| -> Vec<(Curve, [f64; 2])> {
            // quarter arcs of radius 6 lifted by pitch/4 each, as one rational spline per turn
            let mut out = Vec::new();
            let w = std::f64::consts::FRAC_1_SQRT_2;
            for turn in 0..3 {
                let z0 = pitch * f64::from(turn);
                let pts = [
                    [6.0, 0.0, 0.0, 1.0],
                    [6.0, 6.0, 0.125, w],
                    [0.0, 6.0, 0.25, 1.0],
                    [-6.0, 6.0, 0.375, w],
                    [-6.0, 0.0, 0.5, 1.0],
                    [-6.0, -6.0, 0.625, w],
                    [0.0, -6.0, 0.75, 1.0],
                    [6.0, -6.0, 0.875, w],
                    [6.0, 0.0, 1.0, 1.0],
                ];
                let homogeneous = pts
                    .iter()
                    .map(|p| [p[0] * p[3], p[1] * p[3], (z0 + p[2] * pitch) * p[3], p[3]])
                    .collect();
                out.push((
                    Curve::RationalSpline {
                        knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0],
                        homogeneous,
                    },
                    [0.0, 4.0],
                ));
            }
            out
        };
        assert!(canal_clear(&coil(3.0), 1.0, 1e-7).is_ok());
        assert_eq!(canal_clear(&coil(1.5), 1.0, 1e-7), Err(Refusal::ComesBack));
    }

    #[test]
    fn a_corner_is_refused() {
        let path = vec![
            line([0.0; 3], [5.0, 0.0, 0.0]),
            line([5.0, 0.0, 0.0], [5.0, 5.0, 0.0]),
        ];
        assert_eq!(canal_clear(&path, 1.0, 1e-7), Err(Refusal::Corner));
    }

    /// A degree-1 spline through (0, 0, 0), (5, 0, 0) and (5, 5, 0): two straight pieces of one
    /// curve with a right-angle corner at its inner knot, where the pipe would fold. Each piece
    /// is straight, so only the join between them shows it: refused as a corner.
    #[test]
    fn a_corner_inside_one_curve_is_refused() {
        let path = vec![(
            Curve::Spline {
                knots: vec![0.0, 0.0, 1.0, 2.0, 2.0],
                points: vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5.0, 5.0, 0.0]],
            },
            [0.0, 2.0],
        )];
        assert_eq!(canal_clear(&path, 1.0, 1e-7), Err(Refusal::Corner));
        // the same path's two pieces as two curves are refused alike
        let split = vec![
            (
                Curve::Line {
                    start: [0.0, 0.0, 0.0],
                    end: [5.0, 0.0, 0.0],
                },
                [0.0, 1.0],
            ),
            (
                Curve::Line {
                    start: [5.0, 0.0, 0.0],
                    end: [5.0, 5.0, 0.0],
                },
                [0.0, 1.0],
            ),
        ];
        assert_eq!(canal_clear(&split, 1.0, 1e-7), Err(Refusal::Corner));
    }

    /// A spline asked for over an interval off its own (no cells there) is no path: refused,
    /// never certified as nothing.
    #[test]
    fn a_piece_with_no_cells_is_refused() {
        let curve = Curve::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0]],
        };
        assert_eq!(
            canal_clear(&[(curve.clone(), [2.0, 3.0])], 1.0, 1e-7),
            Err(Refusal::Kind)
        );
        assert!(canal_clear(&[(curve, [0.0, 1.0])], 1.0, 1e-7).is_ok());
    }

    /// A tolerance that is not a number, or below 0, is refused before any join is judged by it
    /// (a NaN would let every corner through).
    #[test]
    fn a_tolerance_that_is_not_a_number_is_refused() {
        let path = vec![(
            Curve::Spline {
                knots: vec![0.0, 0.0, 1.0, 2.0, 2.0],
                points: vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5.0, 5.0, 0.0]],
            },
            [0.0, 2.0],
        )];
        for tolerance in [f64::NAN, -1.0, f64::INFINITY] {
            assert_eq!(canal_clear(&path, 1.0, tolerance), Err(Refusal::Tolerance));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
