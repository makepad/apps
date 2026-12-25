
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
    use crate::math::det;

    fn hermite(p1: [f64; 3], d1: [f64; 3], p2: [f64; 3], d2: [f64; 3]) -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::from_array(p1),
            Vec3::from_array(d1),
            Vec3::from_array(p2),
            Vec3::from_array(d2),
            3,
        ))
    }

    fn line(p: [f64; 3], v: [f64; 3], a: f64, b: f64) -> Curve {
        Curve::from(Line::bounded(
            Vec3::from_array(p),
            Vec3::from_array(v),
            &Extent1d::from_min_max(a, b),
            &BoundedLineOptions::default(),
        ))
    }

    /// A line evaluated into a slice keeps the derivative-order limit of `Curve::evaluate`: an
    /// order past it is refused and nothing is written.
    #[test]
    fn a_line_evaluated_into_a_slice_refuses_an_order_past_the_limit() {
        let k = Kernel::default();
        let c = line([0.0; 3], [1.0, 0.0, 0.0], 0.0, 1.0);
        let mut out = vec![Vec3::ZERO; crate::curve::MAX_EVAL_DERIVS + 2];
        assert!(c.evaluate_into(&k, 0.5, false, false, &mut out).is_err());
        assert!(out.iter().all(|p| *p == Vec3::ZERO), "nothing written");
        let mut within = vec![Vec3::ZERO; crate::curve::MAX_EVAL_DERIVS + 1];
        assert!(c.evaluate_into(&k, 0.5, false, false, &mut within).is_ok());
    }

    /// Under proof work a line evaluated into a slice stops as `Curve::evaluate` does on an
    /// order past the limit: the charge comes first, so the work is stopped and the error is the
    /// work's, not an invalid input, and nothing is written.
    #[test]
    fn a_line_evaluated_into_a_slice_under_proof_work_stops_as_evaluate_does() {
        use crate::geom::context::ProofWork;
        let original = Kernel::default();
        let c = line([0.0; 3], [1.0, 0.0, 0.0], 0.0, 1.0);
        let order = crate::curve::MAX_EVAL_DERIVS + 1;
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = original.optional_proof_view(&work).unwrap();
        let whole = c.evaluate(&query, 0.5, order, false, false);
        assert!(
            matches!(whole, Err(SolidError::OutOfFuel { .. })),
            "{whole:?}"
        );
        assert!(work.is_disabled());
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = original.optional_proof_view(&work).unwrap();
        let mut out = vec![Vec3::ZERO; order + 1];
        let into = c.evaluate_into(&query, 0.5, false, false, &mut out);
        assert!(
            matches!(into, Err(SolidError::OutOfFuel { .. })),
            "{into:?}"
        );
        assert!(work.is_disabled());
        assert!(out.iter().all(|p| *p == Vec3::ZERO), "nothing written");
    }

    #[test]
    fn projected_minimum_boundary_checks_each_feasible_direction() {
        let k = Kernel::default();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let c = line([0.0; 3], [1.0, 0.0, 0.0], 0.0, 1.0);
        let normal = Vec3::Z;
        let tol = 1e-6;
        let stationary =
            |t, gap| projected_minimum_stationary(&k, &c, t, &interval, gap, normal, tol).unwrap();
        assert!(stationary(0.0, Vec3::X));
        assert!(!stationary(0.0, -Vec3::X));
        assert!(stationary(1.0, -Vec3::X));
        assert!(!stationary(1.0, Vec3::X));
        assert!(!stationary(0.5, Vec3::X));
        assert!(!stationary(0.5, -Vec3::X));
        assert!(stationary(0.5, Vec3::Y));
        assert!(!stationary(1.5, Vec3::Y));
    }

    /// The curve property solver's status 1 (upstream `return TRUE`: a pseudo box corner
    /// on the view axis of an angle property) comes back as
    /// [`CurvePropertyNote::CornerOnViewAxis`], and the global solve stops on it with the
    /// status 1 it returned before.
    #[test]
    fn issue_15020_the_corner_note_stops_the_global_solve_with_status_1() {
        use crate::curve::curve::p7::PropertyAnalysisOptions;
        use crate::curve::curve::CurvePropertyType;
        use crate::geom::solution_array::OperandObject;
        let k = Kernel::default();
        // a line along the view direction: every pseudo box corner is on the view axis
        let c = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0, 1.0);
        let vecs = [Vec3::ZERO, Vec3::X, Vec3::Z];
        let opts: PropertyAnalysisOptions<'_, OperandObject> = PropertyAnalysisOptions {
            opt_vectors: &vecs,
            ..PropertyAnalysisOptions::default()
        };
        let e = c
            .global_property_analysis(
                &k,
                &Extent1d::from_min_max(0.0, 1.0),
                CurvePropertyType::MinimizeDirectedAngle,
                1e-6,
                &opts,
            )
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(1));
        assert_eq!(e.upstream_status(), Some(1));
        assert_eq!(e.operation(), OP_GS);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert!(e.curve_failure().is_some());
        assert_eq!(
            CurvePropertyNote::CornerOnViewAxis.into_error(),
            e,
            "the solve stops with the note's error"
        );
    }

    #[test]
    fn issue_1776_concave_loop_normal_follows_orientation() {
        let points = [
            [-0.5, -3.5, 0.0],
            [0.5, -3.5, 0.0],
            [0.5, -0.5, 0.0],
            [3.5, -0.5, 0.0],
            [3.5, 0.5, 0.0],
            [0.5, 0.5, 0.0],
            [0.5, 3.5, 0.0],
            [-0.5, 3.5, 0.0],
            [-0.5, 0.5, 0.0],
            [-3.5, 0.5, 0.0],
            [-3.5, -0.5, 0.0],
            [-0.5, -0.5, 0.0],
        ];
        let curves: Vec<_> = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&a, &b)| {
                Curve::from(
                    Line::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b), None)
                        .unwrap(),
                )
            })
            .collect();
        // A counter-clockwise plus-shaped loop (four reflex corners) about +Z: its
        // area vector is +Z, where upstream's weighted turns give -Z.
        let k = Kernel::default();
        assert_eq!(compute_crvs_normal(&k, &curves).unwrap(), Vec3::Z);

        let reversed: Vec<_> = points
            .iter()
            .rev()
            .zip(points.iter().rev().cycle().skip(1))
            .map(|(&a, &b)| {
                Curve::from(
                    Line::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b), None)
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(compute_crvs_normal(&k, &reversed).unwrap(), -Vec3::Z);
    }

    #[test]
    fn normal_of_a_planar_loop() {
        let k = Kernel::default();
        // a counter-clockwise loop in the XY plane made of curved Hermite pieces
        let curves = vec![
            hermite(
                [0.0, 0.0, 0.0],
                [1.0, -0.5, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.5, 0.0],
            ),
            hermite(
                [1.0, 0.0, 0.0],
                [0.5, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-0.5, 1.0, 0.0],
            ),
            hermite(
                [1.0, 1.0, 0.0],
                [-1.0, 0.5, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0, -0.5, 0.0],
            ),
            hermite(
                [0.0, 1.0, 0.0],
                [-0.5, -1.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.5, -1.0, 0.0],
            ),
        ];
        let n = compute_crvs_normal(&k, &curves).unwrap();
        assert!((n.z - 1.0).abs() < 1e-12, "{n:?}");
    }

    #[test]
    fn area_normal_closes_an_open_chain_and_uses_its_plane() {
        let k = Kernel::default();
        // Two chords enclose a triangle in the YZ plane; the closing chord
        // goes back to the first sample without contributing another fan triangle.
        let curves = [
            line([7.0, 10.0, 20.0], [0.0, 1.0, 0.0], 0.0, 2.0),
            line([7.0, 12.0, 21.0], [0.0, 0.0, 1.0], -1.0, 3.0),
        ];
        assert_eq!(compute_crvs_normal(&k, &curves).unwrap(), Vec3::X);
    }

    #[test]
    fn area_normal_is_invariant_under_start_point_and_chord_subdivision() {
        let k = Kernel::default();
        let points = [
            Vec3::new(1e9, -5.0, -35.0),
            Vec3::new(1e9, 5.0, -35.0),
            Vec3::new(1e9, 5.0, -5.0),
            Vec3::new(1e9, 35.0, -5.0),
            Vec3::new(1e9, 35.0, 5.0),
            Vec3::new(1e9, 5.0, 5.0),
            Vec3::new(1e9, 5.0, 35.0),
            Vec3::new(1e9, -5.0, 35.0),
            Vec3::new(1e9, -5.0, 5.0),
            Vec3::new(1e9, -35.0, 5.0),
            Vec3::new(1e9, -35.0, -5.0),
            Vec3::new(1e9, -5.0, -5.0),
        ];
        for start in 0..points.len() {
            let ordered: Vec<_> = points
                .iter()
                .cycle()
                .skip(start)
                .take(points.len())
                .collect();
            let curves: Vec<_> = ordered
                .iter()
                .zip(ordered.iter().cycle().skip(1))
                .flat_map(|(&&a, &&b)| {
                    let mid = (a + b) * 0.5;
                    [(a, mid), (mid, b)].map(|(p, q)| {
                        Curve::from(Line::create_line_segment(3, p, q, None).unwrap())
                    })
                })
                .collect();
            assert_eq!(compute_crvs_normal(&k, &curves).unwrap(), Vec3::X);
        }
    }

    /// The fork's be45e8d (unchanged to eaa998a) unitizes with `SER`: a zero area (no
    /// curves, or collinear ones) is `SM_ERR_INVALID_INPUT` (upstream makes it
    /// `(0, 0, 1)`); a single line is `SM_ERR`.
    #[test]
    fn area_normal_reports_a_zero_area_and_keeps_the_single_line_error() {
        let k = Kernel::default();
        let a = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0, 1.0);
        let b = line([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0, 1.0);
        let collinear = [a.clone(), b];
        let zero_area = |r: Result<Vec3>| matches!(r, Err(SolidError::InvalidInput { .. }));
        assert!(zero_area(compute_crvs_normal(&k, &[])));
        assert!(zero_area(compute_crvs_normal(&k, &collinear)));
        let single = compute_crvs_normal(&k, &[a]).unwrap_err();
        assert_eq!(
            single.curve_failure(),
            Some(&CurveFailure::SingleLinearCurve)
        );
        assert_eq!(single.upstream_status(), Some(SM_ERR));
        assert!(single.is_status_answer());
    }

    /// Straight B-spline segments through `points` in turn (two control points each, so
    /// their samples are the points themselves).
    fn polyline(points: &[[f64; 3]]) -> Vec<Curve> {
        points
            .windows(2)
            .map(|w| {
                Curve::from(
                    crate::nurbs::b_spline_curve::p1::BSplineCurve::create_line_segment(
                        3,
                        Vec3::from_array(w[0]),
                        Vec3::from_array(w[1]),
                    )
                    .unwrap(),
                )
            })
            .collect()
    }

    /// An open planar chain whose chord-closed area cancels exactly still spans its
    /// plane (#21291 review): the answer is that plane's normal in the sense of the
    /// chain's turns (here -2 about Z, so -Z, upstream's weighted-turns answer), not a
    /// refusal. The same chain in the XZ plane answers its plane's normal, +Y (its turns
    /// are +2 about Y).
    #[test]
    fn open_chain_of_cancelling_area_answers_its_plane() {
        let k = Kernel::default();
        let z = polyline(&[
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, -2.0, 0.0],
            [2.0, 0.0, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &z).unwrap(), -Vec3::Z);
        let xz = polyline(&[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [2.0, 0.0, -2.0],
            [2.0, 0.0, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &xz).unwrap(), Vec3::Y);
        // reversed, the chain turns the other way: +Z
        let back = polyline(&[
            [2.0, 0.0, 0.0],
            [2.0, -2.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &back).unwrap(), Vec3::Z);
        // a symmetric S (turns +1 and -1, area 0): the sense of its first turn, +Z
        let s = polyline(&[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &s).unwrap(), Vec3::Z);
    }

    /// The chains above in a tilted plane, offset and scaled (#21291 review): rounding
    /// leaves the chord-closed area of the Z path above `SM_EFF_ZERO` at large scales, but
    /// it is not certainly a direction, so the answer is still the plane's normal (here
    /// in the sense of the turns, as at the origin). The S's rounded points enclose an
    /// area of rounding size whose side decides its sense.
    #[test]
    fn tilted_chains_of_cancelling_area_answer_their_plane_at_every_scale() {
        let k = Kernel::default();
        let u = Vec3::new(det::cos(0.3_f64), det::sin(0.3_f64), 0.0);
        let v = Vec3::new(
            -det::sin(0.3_f64) * det::cos(0.7_f64),
            det::cos(0.3_f64) * det::cos(0.7_f64),
            det::sin(0.7_f64),
        );
        let plane = u.cross(v).unitize().unwrap();
        for scale in [1.0, 10.0, 100.0, 1e3, 1e4] {
            let off = Vec3::new(123.456, 7.89, -3.21) * scale;
            let map = |pts: &[[f64; 2]]| -> Vec<[f64; 3]> {
                pts.iter()
                    .map(|p| (off + (u * p[0] + v * p[1]) * scale).to_array())
                    .collect()
            };
            let z = polyline(&map(&[[0.0, 0.0], [1.0, 1.0], [2.0, -2.0], [2.0, 0.0]]));
            let n = compute_crvs_normal(&k, &z).unwrap();
            assert!((n + plane).length() < 1e-9, "Z path at {scale}: {n:?}");
            // the S's rounded points enclose an area of rounding size, on one side or
            // the other: the answer is the plane's normal on that side
            let s = polyline(&map(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [2.0, 1.0]]));
            let n = compute_crvs_normal(&k, &s).unwrap();
            assert!(
                (n - plane).length() < 1e-9 || (n + plane).length() < 1e-9,
                "S at {scale}: {n:?}"
            );
        }
    }

    /// A chain that does not span a plane, or a closed loop that encloses no area (no
    /// winding, so no sense), still has no normal: `SM_ERR_INVALID_INPUT` with
    /// `(0, 0, 1)` written.
    #[test]
    fn collinear_chain_and_closed_loop_of_no_area_still_refuse() {
        let k = Kernel::default();
        let refused = |curves: &[Curve]| {
            let (n, e) = compute_crvs_normal_written(&k, curves).unwrap();
            n == Vec3::Z && matches!(e, Some(SolidError::InvalidInput { .. }))
        };
        // collinear, with a turn back over itself
        assert!(refused(&polyline(&[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [2.0, 0.0, 0.0]
        ])));
        // collinear and open, out of the XY plane, turning back over itself
        assert!(refused(&polyline(&[
            [0.0, 1.0, 2.0],
            [1.0, 3.0, 5.0],
            [3.0, 7.0, 11.0],
            [2.0, 5.0, 8.0],
        ])));
        // a closed bowtie: its two lobes cancel
        assert!(refused(&polyline(&[
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ])));
        // a chain spanning a plane below the area bound SM_EFF_ZERO
        assert!(refused(&polyline(&[
            [0.0, 0.0, 0.0],
            [1e-7, 1e-7, 0.0],
            [2e-7, -2e-7, 0.0],
            [2e-7, 0.0, 0.0]
        ])));
        // the collinear chain and the bowtie tilted, offset and scaled: rounding leaves
        // an area above SM_EFF_ZERO, but within its own rounding of zero (#21291 review)
        let u = Vec3::new(0.3, 0.5, 0.7);
        let v = Vec3::new(-0.5, 0.3, 0.1);
        for scale in [1.0, 100.0, 1e3, 1e4] {
            let off = Vec3::new(123.456, 7.89, -3.21) * scale;
            let map = |pts: &[[f64; 2]]| -> Vec<[f64; 3]> {
                pts.iter()
                    .map(|p| (off + (u * p[0] + v * p[1]) * scale).to_array())
                    .collect()
            };
            let collinear = map(&[[0.0, 0.0], [1.0, 0.0], [3.0, 0.0], [2.0, 0.0]]);
            assert!(refused(&polyline(&collinear)), "collinear at {scale}");
            let bowtie = map(&[[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]]);
            assert!(refused(&polyline(&bowtie)), "bowtie at {scale}");
        }
    }

    /// An open planar chain whose area is nonzero, but too small for its direction to be
    /// certain to the angular zero, answers its plane's normal on the side of its area,
    /// not of its turns (#21291 review): the Z path with its end raised by `eps` has area
    /// `2 eps` along +Z and turns summing to `eps - 2`.
    #[test]
    fn open_chain_of_small_certain_area_keeps_the_areas_side() {
        let k = Kernel::default();
        for eps in [1e-12, 1e-10, 6e-9, 1e-7] {
            let z = polyline(&[
                [0.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [2.0, -2.0, 0.0],
                [2.0, eps, 0.0],
            ]);
            assert_eq!(compute_crvs_normal(&k, &z).unwrap(), Vec3::Z, "eps {eps}");
        }
    }

    /// A sample that is not finite has no normal: `SM_ERR_INVALID_INPUT` with `(0, 0, 1)`
    /// written, not a NaN normal (#21291 review).
    #[test]
    fn loop_normal_of_a_point_that_is_not_finite_refuses() {
        let k = Kernel::default();
        let seg = |a: [f64; 3], b: [f64; 3]| {
            let d = Vec3::from_array(b) - Vec3::from_array(a);
            line(a, d.to_array(), 0.0, d.length())
        };
        for bad in [f64::NAN, f64::INFINITY] {
            let curves = [
                seg([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                seg([1.0, 0.0, 0.0], [bad, 1.0, 0.0]),
                seg([bad, 1.0, 0.0], [0.0, 0.0, 0.0]),
            ];
            let (n, e) = compute_crvs_normal_written(&k, &curves).unwrap();
            assert_eq!(n, Vec3::Z);
            assert!(matches!(e, Some(SolidError::InvalidInput { .. })), "{e:?}");
        }
    }

    /// A certain area decides even when its fan vectors are nearly parallel (#21291
    /// review): the chain far along X encloses -1.000002e-3 about Z, certain in sense under the
    /// componentwise rounding bound (2e-8) though not under `(N + 8) u S` (1e-2); its
    /// turns point the other way. A long thin closed rectangle (1000 by 1e-5 in 40000
    /// segments) has a certain area 0.02 the same way and answers +Z, as main did.
    #[test]
    fn nearly_parallel_fans_keep_their_certain_area() {
        let k = Kernel::default();
        let far = polyline(&[
            [0.0, 0.0, 0.0],
            [1e6, 0.0, 0.0],
            [1e6 + 1.0, 1.0, 0.0],
            [1e6 + 2.0, -2.0, 0.0],
            [1e6 + 2.0, -1e-9, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &far).unwrap(), -Vec3::Z);
        let mut pts = Vec::new();
        for i in 0..=20000 {
            pts.push([f64::from(i) * 0.05, 0.0, 0.0]);
        }
        for i in (0..20000).rev() {
            pts.push([f64::from(i) * 0.05, 1e-5, 0.0]);
        }
        pts.push([0.0, 0.0, 0.0]);
        assert_eq!(compute_crvs_normal(&k, &polyline(&pts)).unwrap(), Vec3::Z);
    }

    /// A Z path flattened to within the kernel's angular zero of a line (turns of
    /// 4e-7) has no plane, as a collinear chain has none: `SM_ERR_INVALID_INPUT`. Less
    /// flat (1e-5) it answers the plane in the sense of its turns, -Z.
    #[test]
    fn flat_z_path_within_the_angular_zero_is_collinear() {
        let k = Kernel::default();
        let z = |h: f64| {
            polyline(&[
                [0.0, 0.0, 0.0],
                [1.0, h, 0.0],
                [2.0, -2.0 * h, 0.0],
                [2.0, 0.0, 0.0],
            ])
        };
        let (n, e) = compute_crvs_normal_written(&k, &z(4e-7)).unwrap();
        assert_eq!(n, Vec3::Z);
        assert!(matches!(e, Some(SolidError::InvalidInput { .. })), "{e:?}");
        assert_eq!(compute_crvs_normal(&k, &z(1e-5)).unwrap(), -Vec3::Z);
        // a chain whose widest triangle is flat to 1.5e-6 but which kinks by 1e-3 near
        // its start spans a plane, so it is answered: its area cancels and its turn sum
        // (about 1e-6 of a weight 0.75) is below the angular zero, so its first turn
        // (-1e-3 rad, at the kink) decides, -Z
        let kinked = polyline(&[
            [0.0, 0.0, 0.0],
            [1e-3, 1e-6, 0.0],
            [1.0, -1.5e-6, 0.0],
            [1.5, 1.2485e-6, 0.0],
            [2.0, 0.0, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &kinked).unwrap(), -Vec3::Z);
    }

    /// Finite samples so large that their sums overflow (1e80 and 1e155 squares, whose
    /// area vector's length or cross products overflow, and a parallelogram at 2^516
    /// whose area 2^497 is finite but whose offsets' lengths overflow) are scaled by a
    /// power of two and answer their normal, +Z (main answered a zero or NaN vector).
    #[test]
    fn loop_normal_of_samples_too_large_is_scaled() {
        let k = Kernel::default();
        for size in [1e80, 1e155] {
            let square = polyline(&[
                [0.0, 0.0, 0.0],
                [size, 0.0, 0.0],
                [size, size, 0.0],
                [0.0, size, 0.0],
                [0.0, 0.0, 0.0],
            ]);
            assert_eq!(
                compute_crvs_normal(&k, &square).unwrap(),
                Vec3::Z,
                "{size:e}"
            );
        }
        let (l, d) = (det::powi(2f64, 516), det::powi(2f64, -20));
        let parallelogram = polyline(&[
            [0.0, 0.0, 0.0],
            [l, 1.0, 0.0],
            [2.0 * l, 2.0 + d, 0.0],
            [l, 1.0 + d, 0.0],
            [0.0, 0.0, 0.0],
        ]);
        assert_eq!(compute_crvs_normal(&k, &parallelogram).unwrap(), Vec3::Z);
    }

    /// The fork's be45e8d evaluates its samples with `SER(EvaluatePoint)`: a curve whose
    /// point evaluation fails (a composite curve: `SmCurve::EvaluatePoint`, `SM_ERR`) makes
    /// the call fail with that status (upstream ignores the status and keeps the previous
    /// point).
    #[test]
    fn area_normal_returns_a_failed_point_evaluation() {
        let k = Kernel::default();
        let segment = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0, 1.0);
        let composite = Curve::from(
            crate::curve::composite_curve::CompositeCurve::with_curves(
                3,
                vec![segment],
                false,
                None,
                None,
            )
            .unwrap(),
        );
        let side = line([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0, 1.0);
        let curves = [side, composite];
        assert!(matches!(
            compute_crvs_normal(&k, &curves),
            Err(e) if crate::error::upstream_status(&e) == Some(SM_ERR)
        ));
    }

    #[test]
    fn single_line_has_no_normal() {
        let k = &Kernel::default();
        let l = line([0.0; 3], [1.0, 0.0, 0.0], 0.0, 1.0);
        assert!(compute_crvs_normal(k, &[l]).is_err());
    }

    #[test]
    fn arc_length_on_a_line() {
        let k = Kernel::default();
        let l = line([0.0; 3], [2.0, 0.0, 0.0], 0.0, 5.0);
        let ivl = l.natural_interval();
        let r = l
            .find_parameter_at_arc_length(&k, ivl.min(), 0.25 * ivl.length() * 2.0)
            .unwrap();
        assert!(r.converged);
        assert!(!r.past_end);
        let back = l.find_parameter_at_arc_length(&k, ivl.max(), -1e6).unwrap();
        assert!(back.past_end);
    }

    #[test]
    fn closest_point_on_a_hermite_curve() {
        let k = &Kernel::default();
        let c = hermite(
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [1.0, -1.0, 0.0],
        );
        let ivl = c.natural_interval();
        let (found, sol): (bool, Solution<()>) = c
            .local_point_solve(
                k,
                &ivl,
                SolverOperation::Minimize,
                Vec3::new(1.0, 2.0, 0.0),
                &PointSolveOptions::default(),
                0.4,
            )
            .unwrap();
        assert!(found);
        assert!((sol.start.parameters[0] - 0.5).abs() < 1e-8);
    }

    /// A ray solve without its distance tolerance or its vectors is the caller's error, naming
    /// the option left out, with the C++'s `NER` status: never a stage failure (a defect).
    #[test]
    fn a_ray_solve_without_an_option_names_it_and_is_no_defect() {
        let k = &Kernel::default();
        let c = hermite(
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [1.0, -1.0, 0.0],
        );
        let ivl = c.natural_interval();
        let dir = [Vec3::new(0.0, -1.0, 0.0)];
        for op in [
            SolverOperation::Rayfire,
            SolverOperation::Signed3dDirectedMinimize,
        ] {
            for (opts, option) in [
                (
                    PointSolveOptions {
                        vectors: Some(&dir),
                        ..PointSolveOptions::default()
                    },
                    PointSolveOption::DistanceTolerance,
                ),
                (
                    PointSolveOptions {
                        distance_tolerance: Some(1e-6),
                        ..PointSolveOptions::default()
                    },
                    PointSolveOption::Vectors,
                ),
            ] {
                let e = c
                    .local_point_solve::<()>(k, &ivl, op, Vec3::new(1.0, 2.0, 0.0), &opts, 0.4)
                    .unwrap_err();
                assert_eq!(
                    e.curve_failure(),
                    Some(&CurveFailure::PointSolveOptionMissing { option }),
                    "{op:?}"
                );
                assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{op:?}");
                assert!(!e.is_defect(), "{op:?} {option:?}");
                assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
                assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
            }
        }
    }

    #[test]
    fn an_intersection_is_decided_by_the_distance_not_by_where_the_search_stops() {
        // #17735: C(t) = (0.1 t (t - 1), 0.1 (1 - (1 - t)^3)) has |C'| < 1, so the search
        // for a point on it divides F by |C'|. Its end C(1) = (0, 0.1) is a stationary
        // point of the distance to P = C(0): the gap there is square to the tangent, so the
        // search can stop at t = 1, 0.1 from P. That stop is no answer: the solution keeps
        // its real distance, and the intersection keeps only points within its tolerance.
        use crate::curve::curve::p1::GlobalPointSolveOptions;
        use crate::geom::global_solver::SolutionRequested;
        use crate::geom::solution_array::OperandObject;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let k = &Kernel::default();
        let third = 1.0 / 30.0;
        let pw = [(0.0, 0.0), (-third, 0.1), (-third, 0.1), (0.0, 0.1)]
            .iter()
            .map(|&(x, y)| CPoint::from_point(Vec3::new(x, y, 0.0)))
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let c = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(pw, 3, knots).unwrap(),
            3,
            false,
        ));
        let ivl = c.natural_interval();
        let p = Vec3::ZERO;
        let (found, at_end): (bool, Solution<()>) = c
            .local_point_solve_held(
                k,
                &ivl,
                SolverOperation::Minimize,
                p,
                &PointSolveOptions::default(),
                1.0,
                true,
            )
            .unwrap();
        let t = at_end.start.parameters[0];
        let gap = c.evaluate_point(k, t).unwrap().distance(p);
        assert!(found);
        assert!(
            (at_end.start.solution_value - gap).abs() < 1e-15,
            "{t} {gap}"
        );
        assert!(
            (t - 1.0).abs() < 1e-9 && (gap - 0.1).abs() < 1e-9,
            "{t} {gap}"
        );
        let tol = 1e-9;
        let sols = c
            .global_point_solve(
                k,
                &ivl,
                SolverOperation::Intersect,
                p,
                tol,
                SolutionRequested::All,
                &GlobalPointSolveOptions::<OperandObject>::default(),
            )
            .unwrap();
        assert!(!sols.is_empty());
        for s in sols.as_slice() {
            let t = s.start.parameters[0];
            assert!(c.evaluate_point(k, t).unwrap().distance(p) <= tol, "{t}");
            assert!(t.abs() < 1e-6, "{t}");
        }
    }

    #[test]
    fn point_extrema_rejects_overflowed_hermite_tangent_without_scaling_forever() {
        let k = &Kernel::default();
        let c = hermite(
            [0.0; 3],
            [f64::MAX / 2.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0; 3],
        );
        let domain = c.natural_interval();
        let mut evaluator = FindPcExtremaEfo::new(
            k,
            &c,
            Vec3::ZERO,
            domain,
            EFF_ZERO_SQ,
            SolverOperation::Minimize,
        );
        let mut value = FunctionValue::default();
        let infinite = evaluator.evaluate(0.25, &mut value, true).unwrap_err();
        assert_eq!(
            infinite.curve_failure(),
            Some(&CurveFailure::InfiniteTangent { t: 0.25 })
        );
        assert_eq!(infinite.upstream_status(), Some(1001));
        let (found, _): (bool, Solution<()>) = c
            .local_point_solve(
                k,
                &domain,
                SolverOperation::Minimize,
                Vec3::ZERO,
                &PointSolveOptions::default(),
                0.25,
            )
            .unwrap();
        assert!(!found);
    }

    /// The quarter circle of radius 5 about the origin from (5, 0) to (0, 5), as the
    /// rational quadratic B-spline a round's edge is.
    fn quarter_circle() -> Curve {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let pw = vec![
            CPoint::new(5.0, 0.0, 0.0, 1.0),
            CPoint::new(5.0 * w, 5.0 * w, 0.0, w),
            CPoint::new(0.0, 5.0, 0.0, 1.0),
        ];
        let nurb = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
    }

    /// #2546 (WR-740): the closest point of an arc to a point `rho` from its centre is the
    /// arc's point at the point's angle, `5 - rho` away. Newton's derivative there is
    /// `C'.C' rho / 5`; upstream's limit holds it at `0.05 C'.C'` and the solve runs out of
    /// iterations, from within about R / 100 of the centre. Here it is Newton's, and the
    /// point is found down to rho = 1e-6.
    #[test]
    fn issue_2546_closest_point_from_near_an_arcs_centre() {
        let c = quarter_circle();
        let ivl = c.natural_interval();
        let angle = 30f64.to_radians();
        for rho in [1e-2, 1e-4, 1e-6] {
            let p = Vec3::new(rho * det::cos(angle), rho * det::sin(angle), 0.0);
            {
                let k = Kernel::default();
                let (found, sol): (bool, Solution<()>) = c
                    .local_point_solve(
                        &k,
                        &ivl,
                        SolverOperation::Minimize,
                        p,
                        &PointSolveOptions::default(),
                        0.05,
                    )
                    .unwrap();
                assert!(found, "rho {rho}");
                let q = c.evaluate_point(&k, sol.start.parameters[0]).unwrap();
                let at = det::atan2(q.y, q.x);
                // the solve stops where the gap is square to the tangent within EFF_ZERO,
                // an angle of (rho / R) (at - angle) there: the point is as ill-conditioned
                // as R / rho, its distance not
                assert!(
                    (at - angle).abs() * rho <= EFF_ZERO * 5.0,
                    "rho {rho}: angle {at}"
                );
                let want = 5.0 - rho;
                assert!(
                    (sol.start.solution_value - want).abs() < 1e-12,
                    "rho {rho}: {} vs {want}",
                    sol.start.solution_value
                );
            }
        }
    }

    #[test]
    fn crossing_lines_intersect_locally() {
        let k = &Kernel::default();
        let a = hermite([0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = hermite(
            [0.5, -1.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.5, 1.0, 0.0],
            [0.0, 2.0, 0.0],
        );
        let ivl = a.natural_interval();
        let r = local_curve_intersect(k, &a, &ivl, &b, &ivl, 1e-6, 0.4, 0.6)
            .unwrap()
            .unwrap();
        assert!((r.my_param - 0.5).abs() < 1e-9, "{r:?}");
        assert!((r.other_param - 0.5).abs() < 1e-9, "{r:?}");
        assert!(r.deviation < 1e-9);
    }

    #[test]
    fn optional_local_minimum_preserves_the_exact_ordinary_solution() {
        use crate::geom::context::ProofWork;
        let original = Kernel::default();
        let curve = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), 3));
        let interval = curve.natural_interval();
        let point = Vec3::new(2.5, 2.0, 0.0);
        let options = PointSolveOptions::default();
        let expected = curve
            .local_point_solve::<u64>(
                &original,
                &interval,
                SolverOperation::Minimize,
                point,
                &options,
                0.5,
            )
            .unwrap();
        assert!(expected.0);
        assert!((expected.1.start.parameters[0] - 0.25).abs() < 1e-9);
        assert!((expected.1.start.solution_value - 2.0).abs() < 1e-9);
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = original.optional_proof_view(&work).unwrap();
        let actual = curve
            .local_point_solve::<u64>(
                &query,
                &interval,
                SolverOperation::Minimize,
                point,
                &options,
                0.5,
            )
            .unwrap();
        assert_eq!(actual.0, expected.0);
        assert_eq!(format!("{:?}", actual.1), format!("{:?}", expected.1));
        assert!(!work.is_disabled());
    }

    #[test]
    fn optional_local_scalar_exhaustion_precedes_newton_and_preserves_plain_geometry() {
        use crate::geom::context::ProofWork;
        let original = Kernel::default();
        let curve = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), 3));
        let interval = curve.natural_interval();
        let point = Vec3::new(2.5, 2.0, 0.0);
        let options = PointSolveOptions::default();
        let expected = curve
            .local_point_solve::<u64>(
                &original,
                &interval,
                SolverOperation::Minimize,
                point,
                &options,
                0.5,
            )
            .unwrap();
        let allowance = crate::prism::sheet::READ_WORK;
        let work = ProofWork::new(allowance);
        let query = original.optional_proof_view(&work).unwrap();
        // Full owner and actual view first, then deliberately small scalar headroom.
        assert!(work.charge(Some(u64::try_from(allowance - 8192).unwrap())));
        assert!(
            !work.is_disabled(),
            "the local invocation, not owner/view setup, must stop"
        );
        assert!(matches!(
            curve.local_point_solve::<u64>(
                &query,
                &interval,
                SolverOperation::Minimize,
                point,
                &options,
                0.5,
            ),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
        let after = curve
            .local_point_solve::<u64>(
                &original,
                &interval,
                SolverOperation::Minimize,
                point,
                &options,
                0.5,
            )
            .unwrap();
        assert_eq!(after.0, expected.0);
        assert_eq!(format!("{:?}", after.1), format!("{:?}", expected.1));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
