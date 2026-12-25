
    use super::*;
    use crate::geom::solution_array::ObjectKind;
    use crate::math::Vec3;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(u8);
    impl SolutionObject for H {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Surface
        }
    }

    fn plane() -> Surface {
        let net = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.0, NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let n = crate::nurbs::srf_basic::Surface::new(net, 1, 1, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(n, false))
    }

    fn line() -> Curve {
        let n = NurbCurve::new(
            vec![
                CPoint::new(0.0, 0.5, 0.0, NOW),
                CPoint::new(1.0, 0.5, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Curve::from(BSplineCurve::from_nurb(n, 3, false))
    }

    /// The line `y = 0.5`, `z = 0` from `x = 0` to 1 as a B-spline of degree 2 whose middle
    /// point is at `x = 0.1`: in the plane, but its speed is not constant.
    fn uneven_line() -> Curve {
        let n = NurbCurve::new(
            vec![
                CPoint::new(0.0, 0.5, 0.0, NOW),
                CPoint::new(0.1, 0.5, 0.0, NOW),
                CPoint::new(1.0, 0.5, 0.0, NOW),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        Curve::from(BSplineCurve::from_nurb(n, 3, false))
    }

    fn range(t0: f64, t1: f64) -> Solution<H> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::RangeOfValues;
        s.num_variables = 3;
        s.start.parameters[0] = t0;
        s.start.parameters[1] = t0;
        s.start.parameters[2] = 0.5;
        s.end.parameters[0] = t1;
        s.end.parameters[1] = t1;
        s.end.parameters[2] = 0.5;
        s
    }

    /// A point of the line at `t` (on the plane `z = 0`, at `u = t`, `v = 0.5`).
    fn point_at(t: f64) -> Solution<H> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        s.num_variables = 3;
        s.start.parameters[0] = t;
        s.start.parameters[1] = t;
        s.start.parameters[2] = 0.5;
        s
    }

    /// The combination of `sols` along the line lying in the plane, whose interval is
    /// `[0, 1]`.
    fn combined(mut sols: Vec<Solution<H>>) -> Vec<Solution<H>> {
        let k = Kernel::default();
        let mut array = SolutionArray::new();
        for s in &mut sols {
            array.add(s);
        }
        global_curve_intersect_combine_solutions(
            &k,
            &plane(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &line(),
            &Extent1d::from_min_max(0.0, 1.0),
            1e-6,
            &CombineContext::default(),
            &mut array,
        )
        .unwrap();
        array.as_slice().to_vec()
    }

    /// The combination's second phase: a range A (1/100 of the line, long enough to keep,
    /// short of a coincidence) culls a point P inside it, and a short range B (under 1/1000
    /// of the line, across the seam so the first phase keeps it apart from A) is culled for
    /// P. B goes; P stays (upstream clears a solution's cull flag when its outer loop reaches
    /// it, and P comes after A), and A and P both carry B's limit root mark whichever of A
    /// and B comes first along the line, and none where B carries none. (Handing marks on
    /// inside the cull loop left A unmarked when A came first.)
    #[test]
    fn a_range_that_culls_a_point_takes_the_mark_culled_into_it() {
        let short = |t0: f64, marked: bool| {
            let mut b = range(t0, t0 + 5e-4);
            b.start.parameters[2] = 1.5;
            b.end.parameters[2] = 1.5;
            b.limit_root = marked;
            b
        };
        for marked in [true, false] {
            // A before B, then B before A
            for sols in [
                vec![range(0.40, 0.41), short(0.404, marked), point_at(0.405)],
                vec![short(0.2, marked), range(0.40, 0.41), point_at(0.405)],
            ] {
                let got: Vec<_> = combined(sols)
                    .iter()
                    .map(|s| (s.solution_type, s.start.parameters[0], s.limit_root))
                    .collect();
                assert_eq!(
                    got,
                    vec![
                        (SolutionType::RangeOfValues, 0.40, marked),
                        (SolutionType::SingleValue, 0.405, marked)
                    ]
                );
            }
        }
    }

    /// A coincidence (a range over more than 1/50 of the line, which lies in the plane)
    /// replaces the solutions by the line's drop onto the plane: a range of the drop carries
    /// the limit root mark of a range or a tangent point it replaces and meets along the line
    /// (every point of this line is tangent to the plane; the drop here is one range over the
    /// whole line), and none where nothing replaced carried one.
    #[test]
    fn the_drop_of_a_coincidence_keeps_a_replaced_limit_root_mark() {
        for (range_marked, point_marked) in [(true, false), (false, true), (false, false)] {
            let mut long = range(0.1, 0.5);
            long.limit_root = range_marked;
            let mut tangent = point_at(0.7);
            tangent.limit_root = point_marked;
            let got = combined(vec![long, tangent]);
            assert!(!got.is_empty());
            for s in &got {
                assert_eq!(s.solution_type, SolutionType::RangeOfValues, "{got:?}");
                assert_eq!(s.limit_root, range_marked || point_marked, "{got:?}");
            }
        }
        // the spans a drop's range meets: those of the marked solutions not carried over
        let (mut a, mut b) = (point_at(0.2), range(0.6, 0.3));
        a.limit_root = true;
        assert!(replaced_limit_spans(&[a, b], &[true, false]).is_empty());
        assert_eq!(
            replaced_limit_spans(&[a, b], &[false, false]),
            vec![[0.2, 0.2]]
        );
        b.limit_root = true;
        assert_eq!(
            replaced_limit_spans(&[a, b], &[true, false]),
            vec![[0.3, 0.6]]
        );
        assert_eq!(replaced_limit_spans(&[a, b], &[true]), vec![[0.3, 0.6]]);
        // on a curve of constant speed a drop's range takes the mark where it meets a span
        // widened by the tolerance as a stretch of parameter; on any other, wherever a span
        // is marked, met or not
        let spans = [[0.3, 0.6]];
        let w = Some(1e-6);
        assert!(drop_range_marked(&spans, 0.5, 0.9, w));
        assert!(drop_range_marked(&spans, 0.6 + 5e-7, 0.9, w));
        assert!(!drop_range_marked(&spans, 0.6 + 2e-6, 0.9, w));
        assert!(!drop_range_marked(&spans, 0.0, 0.3 - 2e-6, w));
        assert!(!drop_range_marked(&[], 0.0, 1.0, w));
        assert!(drop_range_marked(&spans, 0.0, 0.1, Some(f64::INFINITY)));
        assert!(drop_range_marked(&spans, 0.0, 0.1, None));
        assert!(drop_range_marked(&spans, 0.9, 1.0, None));
        assert!(!drop_range_marked(&[], 0.0, 1.0, None));
        // the speed: constant on the line of degree 1 with two points (1 over [0, 1]); none
        // claimed on a curve of degree 2 whose points are spaced unevenly
        let k = Kernel::default();
        assert_eq!(constant_speed(&k, &line()).unwrap(), Some(1.0));
        assert_eq!(constant_speed(&k, &uneven_line()).unwrap(), None);
    }

    /// A curve of varying speed (a parabolic arch in the plane, leaving its square between
    /// t ≈ 0.146 and 0.854) whose stretch over [0, 0.1] coincides with the plane, marked as
    /// a limit root: the drop replaces it by two ranges with a gap between them, and both
    /// take the mark, though only the first meets the replaced stretch (no stretch of
    /// parameter holds the tolerance everywhere along such a curve).
    #[test]
    fn the_drop_along_a_curve_of_varying_speed_marks_every_range() {
        let n = NurbCurve::new(
            vec![
                CPoint::new(0.1, 0.5, 0.0, NOW),
                CPoint::new(0.5, 2.5, 0.0, NOW),
                CPoint::new(0.9, 0.5, 0.0, NOW),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let arch = Curve::from(BSplineCurve::from_nurb(n, 3, false));
        let k = Kernel::default();
        let at = |t: f64| arch.evaluate_point(&k, t).unwrap();
        let mut long = Solution::<H>::new();
        long.solution_type = SolutionType::RangeOfValues;
        long.num_variables = 3;
        let (a, b) = (at(0.0), at(0.1));
        long.start.parameters[..3].copy_from_slice(&[0.0, a.x, a.y]);
        long.end.parameters[..3].copy_from_slice(&[0.1, b.x, b.y]);
        long.limit_root = true;
        let mut array = SolutionArray::new();
        array.add(&long);
        let r = global_curve_intersect_combine_solutions(
            &k,
            &plane(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &arch,
            &Extent1d::from_min_max(0.0, 1.0),
            1e-6,
            &CombineContext::default(),
            &mut array,
        );
        r.unwrap();
        let got: Vec<_> = array
            .as_slice()
            .iter()
            .map(|s| (s.solution_type, s.start.parameters[0], s.limit_root))
            .collect();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[1].1 > 0.5, "{got:?}");
        assert!(
            got.iter()
                .all(|&(kind, _, marked)| kind == SolutionType::RangeOfValues && marked),
            "{got:?}"
        );
    }

    #[test]
    fn touching_short_ranges_combine() {
        let k = Kernel::default();
        let mut sols = SolutionArray::new();
        sols.add(&range(0.100, 0.105));
        sols.add(&range(0.105, 0.110));
        // across the surface seam (v jumps by the domain size): kept apart
        let mut seam = range(0.500, 0.505);
        seam.start.parameters[2] = 1.5;
        seam.end.parameters[2] = 1.5;
        sols.add(&seam);
        global_curve_intersect_combine_solutions(
            &k,
            &plane(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &line(),
            &Extent1d::from_min_max(0.0, 1.0),
            1e-6,
            &CombineContext::default(),
            &mut sols,
        )
        .unwrap();
        assert_eq!(sols.len(), 2);
        let first = sols.get_at(0).unwrap();
        assert_eq!(first.end.parameters[0], 0.110);
        assert_eq!(sols.get_at(1).unwrap().start.parameters[0], 0.500);
    }

    /// Two points of one contact (the same line parameter, a line through the plane square
    /// to it) combine into the better one, which takes the merged contact of both: a boxed
    /// crossing and a touching point, or two boxed crossings, give an undecided point with
    /// no unique box (it carries no certified root any more), whichever of the two is kept.
    #[test]
    fn points_combined_into_one_keep_no_box_unless_a_crossing() {
        let k = Kernel::default();
        let n = NurbCurve::new(
            vec![
                CPoint::new(0.3, 0.5, -1.0, NOW),
                CPoint::new(0.3, 0.5, 1.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let across = Curve::from(BSplineCurve::from_nurb(n, 3, false));
        let point = |value: f64, contact: Contact, unique: Option<[[f64; 2]; 2]>| {
            let mut s: Solution<H> = Solution::new();
            s.solution_type = SolutionType::SingleValue;
            s.num_variables = 3;
            s.start.solution_value = value;
            s.start.parameters[..3].copy_from_slice(&[0.5, 0.3, 0.5]);
            s.contact = contact;
            s.unique = unique;
            s
        };
        let boxed = Some([[0.25, 0.35], [0.45, 0.55]]);
        for (first, second) in [
            (
                (1e-9, Contact::Crossing, boxed),
                (2e-9, Contact::Touching, None),
            ),
            (
                (2e-9, Contact::Crossing, boxed),
                (1e-9, Contact::Touching, None),
            ),
            (
                (1e-9, Contact::Crossing, boxed),
                (2e-9, Contact::Crossing, boxed),
            ),
        ] {
            let mut sols = SolutionArray::new();
            sols.add(&point(first.0, first.1, first.2));
            sols.add(&point(second.0, second.1, second.2));
            global_curve_intersect_combine_solutions(
                &k,
                &plane(),
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                &across,
                &Extent1d::from_min_max(0.0, 1.0),
                1e-6,
                &CombineContext::default(),
                &mut sols,
            )
            .unwrap();
            assert_eq!(sols.len(), 1, "{:?}", sols.as_slice());
            let kept = sols.get_at(0).unwrap();
            assert_eq!(kept.solution_type, SolutionType::SingleValue);
            assert_eq!((kept.contact, kept.unique), (Contact::Undecided, None));
        }
    }

    #[test]
    fn leading_point_on_coincident_line_becomes_range() {
        let k = Kernel::default();
        let mut sols = SolutionArray::new();
        let mut s = range(0.2, 0.2);
        s.solution_type = SolutionType::SingleValue;
        sols.add(&s);
        global_curve_intersect_combine_solutions(
            &k,
            &plane(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &line(),
            &Extent1d::from_min_max(0.0, 1.0),
            1e-6,
            &CombineContext::default(),
            &mut sols,
        )
        .unwrap();
        // the line lies on the surface: its drop (an iso line) replaces the point
        // by the whole coincident range
        assert_eq!(sols.len(), 1);
        let r = sols.get_at(0).unwrap();
        assert_eq!(r.solution_type, SolutionType::RangeOfValues);
        assert_eq!(r.start.parameters[..3], [0.0, 0.0, 0.5]);
        assert_eq!(r.end.parameters[..3], [1.0, 1.0, 0.5]);
    }

    #[test]
    fn empty_solutions_stay_empty() {
        let k = Kernel::default();
        let mut sols: SolutionArray<H> = SolutionArray::new();
        global_curve_intersect_combine_solutions(
            &k,
            &plane(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &line(),
            &Extent1d::from_min_max(0.0, 1.0),
            1e-6,
            &CombineContext::default(),
            &mut sols,
        )
        .unwrap();
        assert!(sols.is_empty());
    }

    /// The line and curve intersection failures keep the operation, status and entity of the
    /// bare `Upstream` statuses they replace (a sample); their class is the cause's.
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::{SolverPart, SurfaceFailure};
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 2] = [
            (
                OP_LSI,
                SurfaceFailure::SolverWithout {
                    part: SolverPart::SurfaceCache,
                },
                crate::error::SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                OP_COMBINE,
                SurfaceFailure::Defect {
                    why: "the curve's evaluation returned no first derivative, though it \
                          returns the derivatives 0..=1 asked of it",
                },
                crate::error::SM_ERR,
                ErrorKind::StageFailed,
            ),
        ];
        for (operation, failure, code, kind) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

    /// The torus of radii 30 and 5 about z.
    fn torus(k: &Kernel) -> Surface {
        let mut torus = crate::surface::torus::Torus::new(
            k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            30.0,
            5.0,
            crate::surface::torus::TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(k).unwrap();
        Surface::from(torus)
    }

    /// The parameters at which the line `p + t d` meets the torus of radii `major` and
    /// `minor` about z, from its implicit equation
    /// `(|X|² + R² − r²)² − 4 R² (x² + y²) = 0`: every sign change over `[0, 200]` in
    /// steps of 1e-3, closed in by bisection.
    fn torus_line_roots(p: Vec3, d: Vec3, major: f64, minor: f64) -> Vec<f64> {
        let f = |t: f64| {
            let x = p + t * d;
            let s = x.dot(x) + major * major - minor * minor;
            s * s - 4.0 * major * major * (x.x * x.x + x.y * x.y)
        };
        let mut roots = Vec::new();
        let step = 1.0e-3;
        let mut a = 0.0;
        while a < 200.0 {
            let b = a + step;
            if f(a) == 0.0 || f(a) * f(b) < 0.0 {
                let (mut lo, mut hi) = (a, b);
                for _ in 0..80 {
                    let mid = 0.5 * (lo + hi);
                    if f(lo) * f(mid) <= 0.0 {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                roots.push(0.5 * (lo + hi));
            }
            a = b;
        }
        roots
    }

    /// A ray that enters and leaves a torus near its crown, 2.5° and 2° off the surface
    /// and 2.75 apart, as the search for the infinite region of a two-sided revolve of
    /// 130° / 40° fires it: every crossing is found, the entry before the exit (the
    /// guesses alone gave the exit as the first hit, tangency-labs/solidcraft#20499).
    #[test]
    fn a_line_through_a_torus_near_its_crown_gets_every_crossing() {
        let k = Kernel::default();
        let s = torus(&k);
        let p = Vec3::new(82.388_988_497_226_59, 82.388_988_497_226_59, 10.000_04);
        let d = Vec3::new(
            -0.850_300_871_283_819_5,
            -0.523_935_376_527_776_1,
            -0.049_801_099_552_871_67,
        );
        let expected = torus_line_roots(p, d, 30.0, 5.0);
        // the entry and the exit near the crown, and the two crossings of the tube beyond
        assert_eq!(expected.len(), 4, "{expected:?}");
        assert!((expected[0] - 100.409_930_8).abs() < 1.0e-6, "{expected:?}");
        assert!((expected[1] - 103.163_922_1).abs() < 1.0e-6, "{expected:?}");
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let sols = s
            .base_global_line_intersect::<H>(&k, H(0), &domain, p, d, None, false, 2.0e-5)
            .unwrap();
        let found: Vec<f64> = sols
            .as_slice()
            .iter()
            .map(|sol| {
                assert_eq!(sol.solution_type, SolutionType::SingleValue);
                sol.start.parameters[0]
            })
            .collect();
        assert_eq!(
            found.len(),
            expected.len(),
            "{found:?} against {expected:?}"
        );
        for (t, e) in found.iter().zip(&expected) {
            assert!((t - e).abs() < 1.0e-9, "{found:?} against {expected:?}");
        }
        for sol in sols.as_slice() {
            let [t, u, v] = [0, 1, 2].map(|i| sol.start.parameters[i]);
            let on_surface = s.evaluate_point(&k, Point2::new(u, v)).unwrap();
            assert!(on_surface.distance(p + t * d) < 1.0e-9);
            // each a transversal crossing, typed by its certified root
            assert_eq!(sol.contact, Contact::Crossing, "{t}");
        }
    }

    /// The same ray with "Certify geometry" off: the pass looks for the crossings the guesses
    /// left from its seeds instead of proving them, and finds the same four, the entry first.
    #[test]
    fn a_line_through_a_torus_near_its_crown_gets_every_crossing_with_certify_off() {
        let k = Kernel {
            certify_geometry: false,
            ..Kernel::default()
        };
        let s = torus(&k);
        let p = Vec3::new(82.388_988_497_226_59, 82.388_988_497_226_59, 10.000_04);
        let d = Vec3::new(
            -0.850_300_871_283_819_5,
            -0.523_935_376_527_776_1,
            -0.049_801_099_552_871_67,
        );
        let expected = torus_line_roots(p, d, 30.0, 5.0);
        assert_eq!(expected.len(), 4, "{expected:?}");
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let sols = s
            .base_global_line_intersect::<H>(&k, H(0), &domain, p, d, None, false, 2.0e-5)
            .unwrap();
        let found: Vec<f64> = sols
            .as_slice()
            .iter()
            .map(|sol| sol.start.parameters[0])
            .collect();
        assert_eq!(
            found.len(),
            expected.len(),
            "{found:?} against {expected:?}"
        );
        for (t, e) in found.iter().zip(&expected) {
            assert!((t - e).abs() < 1.0e-9, "{found:?} against {expected:?}");
        }
        // and as a ray, its first hit is the entry
        let ray = s
            .base_global_line_intersect::<H>(&k, H(0), &domain, p, d, None, true, 2.0e-5)
            .unwrap();
        let first = ray.as_slice().first().map(|sol| sol.start.parameters[0]);
        assert!(
            first.is_some_and(|t| (t - expected[0]).abs() < 1.0e-9),
            "{first:?}"
        );
    }

    /// The limit root marks after the combination's culls (`absorbed_marks`): a survivor
    /// carries every mark that reached it, whatever order the culls were made in. A range A
    /// before a short marked range B, with a point P inside both: A culls P, then B is culled
    /// for P; A carries B's mark. The same with B before A, and through a chain (a marked
    /// point culled by a long range L, a short range culled for a point L culls too). A
    /// solution no cull reaches keeps its own mark.
    #[test]
    fn a_culled_limit_root_marks_its_survivor_in_any_order() {
        let (a, b, p) = (0, 1, 2);
        let got = absorbed_marks(&[false, true, false], &[(p, a), (b, p)]);
        assert!(got[a], "{got:?}");
        let (b, a, p) = (0, 1, 2);
        let got = absorbed_marks(&[true, false, false], &[(b, p), (p, a)]);
        assert!(got[a], "{got:?}");
        // the chain: P0 (marked) culled by L1; S2 culled for P3; P3 culled by L1; 4 apart
        let got = absorbed_marks(
            &[true, false, false, false, false],
            &[(2, 3), (0, 1), (3, 1)],
        );
        assert_eq!(got, vec![true, true, true, true, false]);
        let got = absorbed_marks(&[false, false, false, false], &[(3, 2), (2, 1), (1, 0)]);
        assert_eq!(got, vec![false; 4]);
        assert_eq!(absorbed_marks(&[true, false], &[]), vec![true, false]);
    }

    /// A line dipping 2e-6 below the torus's crown where the crown meets the seam crosses it
    /// twice, at 0.5 ± 0.0259 (the gap along the crown's tangent is s⁴/(8R²r), so the dip is
    /// met at s = ±(8R²r·2e-6)^¼ ≈ ±0.518 on a line of length 20), one crossing in a leaf on
    /// each side of the seam. The guesses miss both, and the pass stops at its box limit on
    /// both leaves. A leaf at its limit adds a crossing only below every box any leaf of the
    /// solve at its limit left (`certified_line::publishable_roots`). Here the least line
    /// parameter of those boxes lies between the two crossings: every box before the first,
    /// at 0.4741, is decided, and a box left starts before the second, at 0.5259 (a crossing
    /// in it could come before the second). So the first crossing is published (the work
    /// counter of roots added at the leaf-to-solution boundary), at the implicit equation's
    /// root, and the second is withheld. Which boxes a leaf has decided
    /// within its limit is a property of the budget on this input, not of the geometry. The
    /// one crossing published is a limit root (`Solution::limit_root`), which a ray's parity
    /// count reads (`topology_traverser::is_inner_shell` abandons a ray with one); the leaves
    /// there stop at their limit, so the contact of every solution is undecided.
    #[test]
    fn a_leaf_the_pass_does_not_finish_adds_the_crossings_before_the_boxes_it_left() {
        let k = Kernel::default();
        let s = torus(&k);
        let p = Vec3::new(30.0, -10.0, 5.0 - 2.0e-6);
        let d = Vec3::new(0.0, 20.0, 0.0);
        let expected = torus_line_roots(p, d, 30.0, 5.0);
        assert_eq!(expected.len(), 2, "{expected:?}");
        assert!((expected[0] - 0.474_10).abs() < 1.0e-4, "{expected:?}");
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        k.work_counters.reset();
        let sols = s
            .base_global_line_intersect::<H>(&k, H(0), &domain, p, d, None, false, 1.0e-6)
            .unwrap();
        assert!(k.work_counters.line_leaves_at_limit() > 0);
        assert_eq!(k.work_counters.line_roots_added(), 1);
        for (e, want) in expected.iter().zip([1, 0]) {
            let at = sols
                .as_slice()
                .iter()
                .filter(|sol| {
                    sol.solution_type == SolutionType::SingleValue
                        && (sol.start.parameters[0] - e).abs() < 1.0e-9
                })
                .count();
            assert_eq!(at, want, "{e}: {:?}", sols.as_slice());
        }
        // the crossing published is a limit root, and nothing else is
        assert_eq!(
            sols.as_slice().iter().filter(|sol| sol.limit_root).count(),
            1,
            "{:?}",
            sols.as_slice()
        );
        // the leaves there stop at their limit: every contact is undecided
        assert!(
            sols.as_slice()
                .iter()
                .all(|sol| sol.contact == Contact::Undecided),
            "{:?}",
            sols.as_slice()
        );
        // and so is the line dipping 5e-7 below the crown at 45° (tolerance 1e-6), the
        // guesses' range or points about its two crossings
        let c = 30.0 / 2.0_f64.sqrt();
        let along = Vec3::new(-1.0, 1.0, 0.0) * (1.0 / 2.0_f64.sqrt());
        let p = Vec3::new(c, c, 5.0 - 5.0e-7) - 10.0 * along;
        let sols = s
            .base_global_line_intersect::<H>(
                &k,
                H(0),
                &domain,
                p,
                20.0 * along,
                None,
                false,
                1.0e-6,
            )
            .unwrap();
        assert!(!sols.is_empty());
        assert!(
            sols.as_slice()
                .iter()
                .all(|sol| sol.contact == Contact::Undecided),
            "{:?}",
            sols.as_slice()
        );
    }

    /// A shallow secant of the unit cylinder, 9.09e-5 deep at tolerance 1.0001e-3 (upstream's
    /// tangency test at its step 10): the certified pass types its two crossings, a hair
    /// apart, each a crossing by its certified root, and the line solve's join across the
    /// coincident stretch then makes upstream's range over both (its golden), which takes
    /// two typed solutions in: undecided, its ends' unique boxes dropped.
    #[test]
    fn a_shallow_secant_s_crossings_are_typed_crossings() {
        let k = Kernel::default();
        let mut c = crate::surface::cone::Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            1.0,
            0.0,
            360.0,
            1.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let y: f64 = 1.0 - 2.0e-3 / 22.0;
        let half = (1.0 - y * y).sqrt() / 2.0;
        let sols = s
            .base_global_line_intersect::<H>(
                &k,
                H(0),
                &domain,
                Vec3::new(-1.0, y, 0.5),
                Vec3::new(2.0, 0.0, 0.0),
                Some(&Extent1d::from_min_max(0.0, 1.0)),
                false,
                1.0001e-3,
            )
            .unwrap();
        assert_eq!(sols.len(), 1, "{:?}", sols.as_slice());
        let range = sols.as_slice()[0];
        assert_eq!(range.solution_type, SolutionType::RangeOfValues);
        assert!((range.start.parameters[0] - (0.5 - half)).abs() < 1.0e-9);
        assert!((range.end.parameters[0] - (0.5 + half)).abs() < 1.0e-9);
        assert_eq!((range.contact, range.unique), (Contact::Undecided, None));
    }

    /// A line crossing the unit cylinder exactly on its seam's meridian (along x at y = 0,
    /// z = ½; the seam toward +x) is reported there twice, at `u ≈ 0` and at `u ≈ 2π`, one
    /// point of the net on the two ends of the range (p8's dedupe measures u natively and
    /// never merges them). The two are one contact (answer11, Q1): both crossings, sharing
    /// one id no other solution has, so that the line's two contacts, the entry at
    /// `x = −1` (a certified root) and the seam exit, count twice, not three times. The id
    /// survives the line's rescale (a line vector of length 7), and a ray keeps only its
    /// first hit, the entry, with no id. Before the seam pair the two were undecided (an odd
    /// rest with two points).
    #[test]
    fn a_crossing_on_the_seam_reported_twice_is_one_contact() {
        let k = Kernel::default();
        let mut c = crate::surface::cone::Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            1.0,
            0.0,
            360.0,
            1.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let p = Vec3::new(-2.0, 0.0, 0.5);
        for len in [4.0, 7.0] {
            let sols = s
                .base_global_line_intersect::<H>(
                    &k,
                    H(0),
                    &domain,
                    p,
                    Vec3::new(len, 0.0, 0.0),
                    None,
                    false,
                    1.0e-5,
                )
                .unwrap();
            let all = sols.as_slice();
            assert_eq!(all.len(), 3, "{all:?}");
            let entry = 1.0 / len;
            assert!((all[0].start.parameters[0] - entry).abs() < 1.0e-12);
            assert_eq!(
                (all[0].contact, all[0].shared_contact),
                (Contact::Crossing, None)
            );
            let id = all[1].shared_contact;
            assert!(id.is_some(), "{all:?}");
            for sol in &all[1..] {
                assert!(
                    (sol.start.parameters[0] - 3.0 / len).abs() < 1.0e-12,
                    "{all:?}"
                );
                assert_eq!((sol.contact, sol.shared_contact), (Contact::Crossing, id));
            }
            let (u1, u2) = (all[1].start.parameters[1], all[2].start.parameters[1]);
            assert!(
                u1.min(u2) < 1.0e-9 && u1.max(u2) > domain.max().x - 1.0e-9,
                "{all:?}"
            );
        }
        let ray = s
            .base_global_line_intersect::<H>(
                &k,
                H(0),
                &domain,
                p,
                Vec3::new(4.0, 0.0, 0.0),
                None,
                true,
                1.0e-5,
            )
            .unwrap();
        assert_eq!(ray.len(), 1, "{:?}", ray.as_slice());
        let first = ray.as_slice()[0];
        assert_eq!(
            (first.contact, first.shared_contact),
            (Contact::Crossing, None)
        );
        assert!((first.start.parameters[0] - 0.25).abs() < 1.0e-12);
    }

    /// The solve's leaves are counted by how their pass ended: on the line dipping below
    /// the crown where it meets the seam, some stop at the limit, the others finish, and
    /// none is counted as not run (every leaf's line and domain can be searched).
    #[test]
    fn the_leaves_are_counted_by_how_their_pass_ended() {
        let k = Kernel::default();
        let s = torus(&k);
        let p = Vec3::new(30.0, -10.0, 5.0 - 2.0e-6);
        let d = Vec3::new(0.0, 20.0, 0.0);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        k.work_counters.reset();
        s.base_global_line_intersect::<H>(&k, H(0), &domain, p, d, None, false, 1.0e-6)
            .unwrap();
        assert!(k.work_counters.line_leaves_at_limit() > 0);
        assert!(k.work_counters.line_leaves_finished() > 0);
        assert_eq!(k.work_counters.line_leaves_not_run(), 0);
    }

    /// A line along z inside the torus's hole, 24 from its axis (1 inside its inner
    /// equator), passes no nearer than 1 to the surface. The traversal culls by the line's
    /// distance every leaf and subtree whose box the line misses: a slab or sphere test,
    /// which made the side record undecided over the whole line until the culled strips were
    /// enclosed. Each strip is now excluded by distance, and the record is complete.
    #[test]
    fn a_solve_whose_culled_strips_are_excluded_is_complete() {
        let k = Kernel::default();
        let s = torus(&k);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        k.work_counters.reset();
        let sols = s
            .base_global_line_intersect::<H>(
                &k,
                H(0),
                &domain,
                Vec3::new(0.0, 24.0, -10.0),
                Vec3::new(0.0, 0.0, 20.0),
                None,
                false,
                1.0e-6,
            )
            .unwrap();
        assert_eq!(sols.len(), 0);
        assert!(k.work_counters.line_strips() > 0);
        assert_eq!(k.work_counters.line_strips_at_limit(), 0);
        assert_eq!(sols.side_record(), &SideRecord::Complete);
    }

    /// The side record a solve returns is in the line's own parameter: the solver runs on
    /// the line scaled to length about 1 (here 20 times shorter), and the record is scaled
    /// back with the solutions before a ray keeps its first. On a line of length 20 through
    /// the torus near its crown, over the line interval [5, 5.2], both crossings (at
    /// 100.409930808 / 20 and 103.163922132 / 20) are typed crossings and the record is
    /// complete. Over [5, 5.0204966], which ends a hair past the first crossing, that
    /// crossing's component reaches the interval's end and is undecided: every interval of
    /// the record lies in the line interval, rounded outward, and holds the solution. The
    /// same line fired as a ray keeps its first hit, and only what starts before it.
    #[test]
    fn the_side_record_is_scaled_back_before_a_ray_keeps_its_first_hit() {
        let k = Kernel::default();
        let s = torus(&k);
        let p = Vec3::new(82.388_988_497_226_59, 82.388_988_497_226_59, 10.000_04);
        let d = 20.0
            * Vec3::new(
                -0.850_300_871_283_819_5,
                -0.523_935_376_527_776_1,
                -0.049_801_099_552_871_67,
            );
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let solve = |end: f64| {
            let interval = Extent1d::from_min_max(5.0, end);
            s.base_global_line_intersect::<H>(
                &k,
                H(0),
                &domain,
                p,
                d,
                Some(&interval),
                false,
                2.0e-5,
            )
            .unwrap()
        };
        let both = solve(5.2);
        assert_eq!(both.len(), 2);
        assert!(both
            .as_slice()
            .iter()
            .all(|x| x.contact == Contact::Crossing));
        assert_eq!(both.side_record(), &SideRecord::Complete);
        let end = 5.020_496_6;
        let sols = solve(end);
        let t: Vec<f64> = sols
            .as_slice()
            .iter()
            .map(|x| x.start.parameters[0])
            .collect();
        assert_eq!(t.len(), 1, "{t:?}");
        assert!((t[0] - 100.409_930_808 / 20.0).abs() < 1.0e-9, "{t:?}");
        let SideRecord::Undecided(spans) = sols.side_record() else {
            panic!("{:?}", sols.side_record());
        };
        for &[lo, hi] in spans {
            assert!(lo >= 5.0 - 1.0e-12 && hi <= end + 1.0e-12, "{spans:?}");
        }
        for x in &t {
            assert!(
                spans.iter().any(|&[lo, hi]| lo <= *x && *x <= hi),
                "{x} {spans:?}"
            );
        }

        let ray = s
            .base_global_line_intersect::<H>(&k, H(0), &domain, p, d, None, true, 2.0e-5)
            .unwrap();
        assert_eq!(ray.len(), 1);
        let first = ray.as_slice()[0].start.parameters[0];
        assert!((first - t[0]).abs() < 1.0e-9, "{first} {t:?}");
        match ray.side_record() {
            SideRecord::Undecided(spans) => {
                assert!(spans.iter().all(|&[lo, _]| lo <= first), "{spans:?}");
            }
            SideRecord::Complete => {}
            SideRecord::NotRun => panic!("not run"),
        }
    }

    /// A context with plain caches that keeps the certified pass's searches, or not.
    struct KeepingSearches(Option<RefCell<certified_line::LinePasses>>);

    impl crate::surface::surface::p1::SurfaceSolveContext<H> for KeepingSearches {
        fn build_surface_cache(
            &mut self,
            k: &Kernel,
            surface: &Surface,
            handle: Option<H>,
        ) -> Result<SurfaceCache<H>> {
            super::super::p1::get_surface_cache(k, surface, handle)
        }

        fn face_queries(
            &self,
        ) -> Option<&dyn crate::surface::surface_cache::face_context::FaceQueries<H>> {
            None
        }

        fn line_passes(&self) -> Option<&RefCell<certified_line::LinePasses>> {
            self.0.as_ref()
        }
    }

    /// A solve whose context keeps its operation's searches (`certified_line`, "Reuse within
    /// an operation") searches once and takes the kept search when the same solve comes
    /// again; both answers, side records and contacts included, are the answer of a solve
    /// whose context keeps none. The line is the torus's near its crown: four crossings.
    #[test]
    fn a_repeated_solve_takes_its_kept_search_and_the_same_answer() {
        // (the memos on whatever the build's features: the reuse is what is tested)
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let s = torus(&k);
        let p = Vec3::new(82.388_988_497_226_59, 82.388_988_497_226_59, 10.000_04);
        let d = Vec3::new(
            -0.850_300_871_283_819_5,
            -0.523_935_376_527_776_1,
            -0.049_801_099_552_871_67,
        );
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let solve = |context: &mut KeepingSearches| {
            s.global_line_intersect_with_context::<H>(
                &k,
                Some(H(0)),
                None,
                context,
                &domain,
                p,
                d,
                None,
                false,
                2.0e-5,
            )
            .unwrap()
        };
        let alone = solve(&mut KeepingSearches(None));
        assert_eq!(alone.len(), 4, "{alone:?}");
        assert_eq!(k.work_counters.line_searches_reused(), 0);
        let mut keeping = KeepingSearches(Some(RefCell::default()));
        let searches = k.work_counters.line_solves();
        let first = solve(&mut keeping);
        assert_eq!(k.work_counters.line_solves(), searches + 1);
        assert_eq!(k.work_counters.line_searches_reused(), 0);
        let again = solve(&mut keeping);
        assert_eq!(
            k.work_counters.line_solves(),
            searches + 1,
            "searched again"
        );
        assert_eq!(k.work_counters.line_searches_reused(), 1);
        assert_eq!(first, alone);
        assert_eq!(again, alone);
        assert_eq!(again.side_record(), alone.side_record());
        // a solve on other inputs (a tolerance one rounding wider) finds nothing kept: it
        // searches, and answers as a solve whose context keeps nothing
        let wider = f64::from_bits(2.0e-5_f64.to_bits() + 1);
        let other = |context: &mut KeepingSearches| {
            s.global_line_intersect_with_context::<H>(
                &k,
                Some(H(0)),
                None,
                context,
                &domain,
                p,
                d,
                None,
                false,
                wider,
            )
            .unwrap()
        };
        let other_alone = other(&mut KeepingSearches(None));
        let other_kept = other(&mut keeping);
        assert_eq!(k.work_counters.line_searches_reused(), 1);
        assert_eq!(other_kept, other_alone);
    }

    #[test]
    fn a_bounded_line_crossing_near_leaf_boundary_is_single_crossing() {
        use crate::curve::line::{BoundedLineOptions, Line};
        use crate::geom::global_solver::SolutionRequested;
        use crate::intersect::topology_solver::p1::{CurveRef, TopologySolver};
        use crate::intersect::topology_solver::p2::TopologySolveOptions;
        use crate::query::brep::{BrepQuery, LiveBrepObjects};
        use crate::topology::brep_cache::CacheObject;

        let mut k = Kernel::default();
        let mut torus = crate::surface::torus::Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 150.0, 90.0, 230.0),
            25.0,
            3.0,
            crate::surface::torus::TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let s = Surface::from(torus);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();

        // Cross cleanly inside a patch near an internal leaf split (`u = 0.75 * span`) at a slant
        // whose adjacent leaf pseudo-box touches the line within a 0.02 face tolerance.
        let uv_hit = domain.evaluate(0.7, 0.5);
        let hit_pt = s.evaluate_point(&k, uv_hit).unwrap();
        let norm = s
            .evaluate_normal(&k, uv_hit, Side::Left, Side::Left)
            .unwrap();
        let dir = (norm + 0.35 * Vec3::Z).unitize().unwrap();
        let line = Curve::from(Line::bounded(
            hit_pt - 2.0 * dir,
            dir,
            &Extent1d::from_min_max(0.0, 10.0),
            &BoundedLineOptions {
                scale: 1.0,
                dim: 3,
                ..Default::default()
            },
        ));

        let (mut b, _) = crate::topology::brep::sheet::sheet_on(&mut k, s, 0.025).unwrap();
        let query = BrepQuery::of_brep(&b);
        let cache = query.cache(&k, &b).unwrap();
        let idt = query.effective_identity();
        let live = LiveBrepObjects::new(&mut b, &idt, Some(cache)).unwrap();
        let cref = CurveRef {
            curve: &line,
            handle: CacheObject::Other(crate::geom::object::ObjectRef {
                type_code: Line::TYPE,
                key: crate::geom::attribute::ObjectKey(0),
            }),
        };
        let sols = TopologySolver::brep_curve_solve(
            &k,
            &live,
            Some(CacheObject::Brep),
            cref,
            &line.natural_interval(),
            TopologySolveOptions {
                operation: SolverOperation::Intersect,
                requested: SolutionRequested::All,
                tolerance_3d: 1e-6,
                best_answer_so_far_sq: 0.0,
                opt_vectors: &[],
            },
        )
        .unwrap();
        assert_eq!(sols.len(), 1, "{:?}", sols.as_slice());
        assert_eq!(sols.as_slice()[0].solution_type, SolutionType::SingleValue);
        assert!((sols.as_slice()[0].start.parameters[0] - 2.0).abs() < 1e-9);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
