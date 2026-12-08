
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NlSurface;

    /// A B-spline surface of degrees `p`, `q` over the knot vectors `ku`, `kv` with
    /// the (non-rational) control points `pts` (row `i` = u).
    fn bspline(p: usize, q: usize, ku: &[f64], kv: &[f64], pts: &[[f64; 3]]) -> Surface {
        let nu = ku.len() - p - 1;
        let nv = kv.len() - q - 1;
        let net = (0..nu)
            .map(|i| {
                (0..nv)
                    .map(|j| {
                        let c = pts[i * nv + j];
                        CPoint::new(c[0], c[1], c[2], NOW)
                    })
                    .collect()
            })
            .collect();
        let nurb = NlSurface::new(net, p, q, ku.to_vec(), kv.to_vec()).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    use crate::curve::curve::Curve;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::nurbs::b_spline_curve::p2::ControlPointForm;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::surface::sphere::SphereOptions;
    use crate::surface::torus::TorusOptions;

    const O: Vec3 = Vec3::new(0.0, 0.0, 0.0);
    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    /// Runs the check at `level` and returns its result and the failed reports as
    /// `(reporting type, test number, name, message)`.
    fn failures(s: &Surface, level: u8) -> (bool, Vec<(i64, u64, &'static str, String)>) {
        let k = Kernel::default();
        let mut list = AssertArray::new();
        let ok = s
            .assert_valid(&k, Some(&mut list), level, ObjectKey(1))
            .unwrap();
        let failed = list
            .reports()
            .iter()
            .filter(|r| !r.ok)
            .map(|r| {
                let msg = r.message.as_deref().unwrap_or_default().to_string();
                (r.reporting_type, r.test_index, r.name, msg)
            })
            .collect();
        (ok, failed)
    }

    fn assert_clean(s: &Surface) {
        for level in [0, 1, 2, LEVEL_GIVEN] {
            assert_eq!(failures(s, level), (true, vec![]), "level {level}");
        }
    }

    fn expect(s: &Surface, level: u8, want: &[(i64, u64, &str, &str)]) {
        let (ok, got) = failures(s, level);
        assert!(!ok);
        let got: Vec<_> = got
            .iter()
            .map(|(t, i, n, m)| (*t, *i, *n, m.as_str()))
            .collect();
        assert_eq!(got, want);
    }

    /// The same surface with its NURB form built (`MakeNurb`), so the `SmSurface` and
    /// `SmBSplineSurface` checks run too (a plane builds a temporary one for them anyway).
    fn with_nurb(s: Surface) -> Surface {
        if !matches!(s.kind(), SurfaceKind::Plane(_)) {
            s.kind_with_nurb(&Kernel::default()).unwrap();
        }
        s
    }

    fn plane(su: f64) -> Surface {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        Surface::from(Plane::new(O, X, Y, Vec2::new(su, 1.0), &d))
    }

    fn cylinder() -> Surface {
        Surface::from(Cone::new_cylinder_bounded(
            O, X, Y, 2.0, 0.0, 360.0, 3.0, false, false, false,
        ))
    }

    fn cone(bot: f64) -> Surface {
        Surface::from(Cone::new_bounded(
            O, X, Y, bot, 1.0, 0.0, 360.0, 3.0, false, false, false,
        ))
    }

    fn sphere() -> Surface {
        let d = Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0);
        let opts = SphereOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        Surface::from(Sphere::new(&Kernel::default(), O, X, Y, d, 2.0, opts).unwrap())
    }

    fn torus() -> Surface {
        let d = Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0);
        let opts = TorusOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        Surface::from(Torus::new(&Kernel::default(), O, X, Y, d, 5.0, 1.0, opts).unwrap())
    }

    /// A surface of revolution about z of the line segment `a`-`b`.
    fn revolution(a: [f64; 3], b: [f64; 3]) -> Surface {
        let k = Kernel::default();
        let pts = vec![
            CPoint::new(a[0], a[1], a[2], NOW),
            CPoint::new(b[0], b[1], b[2], NOW),
        ];
        let line = NlCurve::new(pts, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(line, 3, false));
        let d = Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0);
        Surface::from(SurfOfRevolution::new(&k, gen, O, X, Y, d, false).unwrap())
    }

    /// A bicubic patch over a 4 x 4 wavy grid.
    fn bicubic_points() -> Vec<[f64; 3]> {
        let mut pts = Vec::new();
        for i in 0..4 {
            for j in 0..4 {
                pts.push([f64::from(i), f64::from(j), 0.1 * f64::from((i * 3 + j) % 4)]);
            }
        }
        pts
    }

    const BEZ3: [f64; 8] = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];

    #[test]
    fn valid_surfaces_pass_at_every_level() {
        assert_clean(&bspline(3, 3, &BEZ3, &BEZ3, &bicubic_points()));
        for s in [
            plane(1.0),
            cylinder(),
            cone(2.0),
            sphere(),
            torus(),
            revolution([2.0, 0.0, 0.0], [3.0, 0.0, 2.0]),
        ] {
            assert_clean(&s);
            assert_clean(&with_nurb(s));
        }
    }

    #[test]
    fn b_spline_knot_multiplicity_above_degree() {
        // degree 1 in u with the interior knot 0.5 twice
        let mut pts = Vec::new();
        for i in 0..4 {
            for j in 0..2 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        let s = bspline(
            1,
            1,
            &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            &[0.0, 0.0, 1.0, 1.0],
            &pts,
        );
        expect(
            &s,
            2,
            &[(
                B_SPLINE_SURFACE_TYPE,
                1,
                "Bad Knot Multiplicity",
                "SmBSplineSurface Knot multiplicity greater than surface degree",
            )],
        );
    }

    #[test]
    fn b_spline_internal_pole() {
        // the middle row of a degree-1 (u) net collapsed to one point at a C0 knot
        let mut pts = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        for p in pts.iter_mut().skip(3).take(3) {
            *p = [1.0, 1.0, 1.0];
        }
        let s = bspline(
            1,
            2,
            &[0.0, 0.0, 0.5, 1.0, 1.0],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &pts,
        );
        expect(
            &s,
            2,
            &[
                (
                    SURFACE_TYPE,
                    4,
                    "Bad Surf Discontinuity",
                    "Surface sampled IsoLine contains a G1 or C0 discontinuity across a Knot Value",
                ),
                (
                    B_SPLINE_SURFACE_TYPE,
                    2,
                    "Bad Internal Pole",
                    "SmBSplineSurface has an Internal pole caused by combinations of coincident CPts",
                ),
            ],
        );
    }

    /// The failed reports' (class, test) of `s` at level 0 on kernel `k`.
    fn failed_tests(k: &Kernel, s: &Surface) -> (bool, Vec<(i64, u64)>) {
        let mut list = AssertArray::new();
        let ok = s.assert_valid(k, Some(&mut list), 0, ObjectKey(1)).unwrap();
        let failed = list
            .reports()
            .iter()
            .filter(|r| !r.ok)
            .map(|r| (r.reporting_type, r.test_index))
            .collect();
        (ok, failed)
    }

    fn torus_over(v0: f64, v1: f64, major: f64, minor: f64) -> Surface {
        let d = Extent2d::from_bounds(0.0, v0, 360.0, v1);
        let opts = TorusOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        Surface::from(Torus::new(&Kernel::default(), O, X, Y, d, major, minor, opts).unwrap())
    }

    /// WR-538 (the fork's tangency-labs/smlib@0cd9d08, #482): a torus whose V interval
    /// runs past a turn. Upstream tests the U interval twice and never the V one; the V
    /// test (4) fails.
    #[test]
    fn wr_538_torus_check_reads_its_v_interval() {
        let s = torus_over(0.0, 400.0, 5.0, 1.0);
        let k = Kernel::default();
        let (ok, fixed) = failed_tests(&k, &s);
        assert!(!ok);
        assert!(fixed.contains(&(TORUS_TYPE, 4)), "{fixed:?}");
        assert!(!fixed.contains(&(TORUS_TYPE, 3)), "{fixed:?}");
    }

    /// WR-539 (the fork's tangency-labs/smlib@daba678): the spindle torus R 1, r 2 has its
    /// apexes at V = +-120. Upstream fails every spindle torus with a whole turn of U and
    /// reports nothing; here V [0, 360] reports test 5 and the outer sheet V [-120, 120]
    /// passes.
    #[test]
    fn wr_539_spindle_torus_reports_an_apex_inside() {
        let whole = torus_over(0.0, 360.0, 1.0, 2.0);
        let outer = torus_over(-120.0, 120.0, 1.0, 2.0);
        let k = Kernel::default();
        let (ok, fixed) = failed_tests(&k, &whole);
        assert!(!ok);
        assert!(fixed.contains(&(TORUS_TYPE, 5)), "{fixed:?}");
        let (_, outer_fixed) = failed_tests(&k, &outer);
        assert!(!outer_fixed.contains(&(TORUS_TYPE, 5)), "{outer_fixed:?}");
        // the class's table stays upstream's five checks (SM_GetAssertLabelList)
        assert_eq!(assert_label_list(TORUS_TYPE, 0).len(), 5);
    }

    /// tangency-labs/solidcore#1515 (WR-505): a horn torus (major radius = minor radius)
    /// touches its axis, where the corner rows of its NURB coincide. Upstream's
    /// `HasInternalPole` tests one row one step too far at each repeated knot and reports
    /// a pole there; testing the row through the knot finds none.
    #[test]
    fn issue_1515_horn_torus_has_no_internal_pole() {
        use crate::geom::axis2_placement::Axis2Placement;

        // the tube runs from the inner pole (-180 degrees) once round, so the pole is the
        // NURB's boundary and its corner rows are the ones on the axis
        let d = Extent2d::from_bounds(0.0, -180.0, 360.0, 180.0);
        let horn = |k: &Kernel| {
            let opts = TorusOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            };
            let t =
                Torus::create_canonical(k, &Axis2Placement::default(), 5.0, 5.0, opts, Some(&d))
                    .unwrap();
            let s = Surface::from(t);
            let part = make_nurb(k, &s).unwrap().unwrap();
            has_internal_pole(k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
        };

        let k = Kernel::default();
        assert!(!horn(&k), "no internal pole on the horn torus");
    }

    /// A real pole at a double knot (row 2 of a 5 x 3 net, collapsed to one point at the
    /// knot 0.5) is found. Upstream tests the corner row one step further
    /// (row 3) at that knot, so it misses the pole (WR-505, #1515).
    #[test]
    fn issue_1515_real_pole_at_a_double_knot_is_found() {
        let mut pts = Vec::new();
        for i in 0..5 {
            for j in 0..3 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        for p in pts.iter_mut().skip(6).take(3) {
            *p = [2.0, 1.0, 1.0];
        }
        let s = bspline(
            2,
            2,
            &[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &pts,
        );
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        assert!(
            has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap(),
            "the pole at the double knot is found"
        );
    }

    /// The goldens' `ovf0263` net (degree 3 by 1, 5 x 5): its V knot 0.25 is repeated 3
    /// times, more than degree + 1, so the walk has no row to compare there. The knot is
    /// skipped (no pole is reported without a coincidence test), test 1 reports the
    /// multiplicity, and upstream's row index (one past the net) is not read. With no
    /// pole, test 5 then runs, as in upstream's order. The test proves only the pole skip.
    #[test]
    fn a_knot_repeated_past_degree_plus_one_is_not_a_pole() {
        let xs = [
            0.619_092_368_149_524_5,
            0.773_865_460_186_905_6,
            0.928_638_552_224_286_8,
            1.083_411_644_261_668,
            0.619_092_368_149_524_5,
        ];
        let ys = [
            0.309_546_184_074_762_25,
            0.464_319_276_112_143_4,
            0.619_092_368_149_524_5,
            0.773_865_460_186_905_6,
            0.928_638_552_224_286_8,
        ];
        let zs = [
            [
                -0.069_466_878_423_028_26,
                -0.158_859_253_527_507_32,
                -0.057_906_515_715_139_88,
                0.164_432_402_001_120_6,
                -0.185_682_426_738_735_83,
            ],
            [
                -0.141_088_819_553_874_67,
                0.091_056_928_588_417_02,
                0.148_379_971_858_609_74,
                -0.017_864_641_637_210_046,
                0.102_006_149_419_652_04,
            ],
            [
                0.057_604_537_359_578_44,
                0.037_936_554_061_692_315,
                0.178_585_131_715_707_3,
                -0.057_522_390_266_957_63,
                -0.143_358_338_095_772_42,
            ],
            [
                0.025_494_854_024_519_058,
                -0.147_183_825_340_435_34,
                0.148_141_842_382_298_52,
                0.182_980_335_462_639_92,
                -0.091_400_093_294_920_9,
            ],
            [
                -0.069_466_878_423_028_26,
                -0.158_859_253_527_507_32,
                -0.057_906_515_715_139_88,
                0.164_432_402_001_120_6,
                -0.185_682_426_738_735_83,
            ],
        ];
        let mut pts = Vec::new();
        for (x, row) in xs.iter().zip(zs) {
            for (y, z) in ys.iter().zip(row) {
                pts.push([*x, *y, z]);
            }
        }
        let s = bspline(
            3,
            1,
            &[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0],
            &[0.0, 0.0, 0.25, 0.25, 0.25, 1.0, 1.0],
            &pts,
        );
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        assert!(!has_internal_pole(&k, &s, &part, 0.0).unwrap());
        let mut list = AssertArray::new();
        let ok = s
            .assert_valid(&k, Some(&mut list), 2, ObjectKey(1))
            .unwrap();
        let failed: Vec<_> = list
            .reports()
            .iter()
            .filter(|r| !r.ok)
            .map(|r| (r.reporting_type, r.test_index))
            .collect();
        assert!(!ok);
        // test 5 runs once no internal pole is found (upstream's order). Why it fails is
        // MEASURED, not asserted here: the net closes in U (its last U row repeats its first),
        // and test 5's 170-degree turn-back check trips only on the V = 4 column of poles,
        // at 172.9 degrees between P2->P3 and P3->P4
        assert_eq!(
            failed,
            [
                (SURFACE_TYPE, 4),
                (B_SPLINE_SURFACE_TYPE, 1),
                (B_SPLINE_SURFACE_TYPE, 5)
            ]
        );
    }

    /// The knots of a degree-2 direction with a full break at 0.5 (6 rows: the left piece's
    /// rows 0 to 2, the right piece's rows 3 to 5), and of a single degree-2 span (3 rows).
    const FULL_BREAK: [f64; 9] = [0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0];

    /// A degree 2 x 2 surface with a full break at u = 0.5 (`u_break`) or v = 0.5, on the
    /// grid `(i, j, 0)` of its 6 x 3 (or 3 x 6) net, after `edit` changes the net (indexed
    /// along the break's direction first).
    fn full_break(u_break: bool, edit: impl Fn(&mut [[f64; 3]], usize)) -> bool {
        let mut along: Vec<[f64; 3]> = Vec::new();
        for i in 0..6 {
            for j in 0..3 {
                along.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        edit(&mut along, 3);
        let s = if u_break {
            bspline(2, 2, &FULL_BREAK, &BEZ2, &along)
        } else {
            // transposed: net point (j, i) is along[i][j], with x and y swapped
            let mut pts = vec![[0.0; 3]; 18];
            for i in 0..6 {
                for j in 0..3 {
                    let p = along[i * 3 + j];
                    pts[j * 6 + i] = [p[1], p[0], p[2]];
                }
            }
            bspline(2, 2, &BEZ2, &FULL_BREAK, &pts)
        };
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
    }

    const BEZ2: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    /// #17028: a full break (multiplicity degree + 1) on a plain grid has no pole, along U
    /// or V. Each row is three distinct points, so no piece's iso line at the knot is a
    /// point. Before, the V walk compared no points there and reported one.
    #[test]
    fn a_full_break_on_a_plain_grid_is_not_a_pole() {
        assert!(!full_break(true, |_, _| {}));
        assert!(!full_break(false, |_, _| {}));
    }

    /// #17028: the right piece's rows 3 and 4 equal (each still three distinct points) is
    /// no pole: no row collapses.
    #[test]
    fn equal_rows_at_a_full_break_are_not_a_pole() {
        let copy_row = |pts: &mut [[f64; 3]], n: usize| {
            for j in 0..n {
                pts[4 * n + j] = pts[3 * n + j];
            }
        };
        assert!(!full_break(true, copy_row));
        assert!(!full_break(false, copy_row));
    }

    /// #17028: the left piece's end row (row 2) collapsed to one point makes that piece's
    /// iso line at u = 0.5 the point `sum N_j(v) P = P`, a pole inside the surface.
    /// Before, the walk never looked at that row.
    #[test]
    fn a_collapsed_left_end_row_at_a_full_break_is_a_pole() {
        let collapse = |pts: &mut [[f64; 3]], n: usize| {
            for j in 0..n {
                pts[2 * n + j] = [2.0, 1.0, 0.0];
            }
        };
        assert!(full_break(true, collapse));
        assert!(full_break(false, collapse));
    }

    /// #17028: the right piece's start row (row 3) collapsed to one point is a pole the
    /// same way.
    #[test]
    fn a_collapsed_right_start_row_at_a_full_break_is_a_pole() {
        let collapse = |pts: &mut [[f64; 3]], n: usize| {
            for j in 0..n {
                pts[3 * n + j] = [3.0, 1.0, 0.0];
            }
        };
        assert!(full_break(true, collapse));
        assert!(full_break(false, collapse));
    }

    /// The knots of a degree-2 direction with one simple interior knot at 0.5 (4 rows; at
    /// 0.5 only rows 1 and 2 have nonzero basis functions).
    const SIMPLE_KNOT: [f64; 7] = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];

    /// As [`full_break`] with a simple knot at 0.5 instead (a 4 x 3 or 3 x 4 net).
    fn simple_knot(u_break: bool, edit: impl Fn(&mut [[f64; 3]], usize)) -> bool {
        let mut along: Vec<[f64; 3]> = Vec::new();
        for i in 0..4 {
            for j in 0..3 {
                along.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        edit(&mut along, 3);
        let s = if u_break {
            bspline(2, 2, &SIMPLE_KNOT, &BEZ2, &along)
        } else {
            let mut pts = vec![[0.0; 3]; 12];
            for i in 0..4 {
                for j in 0..3 {
                    let p = along[i * 3 + j];
                    pts[j * 4 + i] = [p[1], p[0], p[2]];
                }
            }
            bspline(2, 2, &BEZ2, &SIMPLE_KNOT, &pts)
        };
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
    }

    /// Rows 1 and 2 (the two rows nonzero at the simple knot 0.5) collapsed to one point.
    fn collapse_simple_knot_rows(pts: &mut [[f64; 3]], n: usize) {
        for i in 1..3 {
            for j in 0..n {
                pts[i * n + j] = [1.5, 1.0, 0.0];
            }
        }
    }

    /// A simple knot on a plain grid is no pole, along U or V.
    #[test]
    fn a_simple_knot_on_a_plain_grid_is_not_a_pole() {
        assert!(!simple_knot(true, |_, _| {}));
        assert!(!simple_knot(false, |_, _| {}));
    }

    /// #17056 review: rows 1 and 2 collapsed to one point `P` make the iso line at the
    /// simple v knot 0.5 the point `(N_1 + N_2)(0.5) P = P`, a pole, and the V walk finds
    /// it. A singularity check at v = greville(2) = 0.75, off the knot line, would
    /// reject it despite the coincident active control points.
    #[test]
    fn a_collapsed_span_at_a_simple_v_knot_is_a_pole() {
        assert!(simple_knot(false, collapse_simple_knot_rows));
    }

    /// At the simple U knot, only rows 1 and 2 contribute, so the whole iso line
    /// equals their common point. The Greville parameter 0.75 is off that knot.
    #[test]
    fn a_collapsed_span_at_a_simple_u_knot_is_a_pole() {
        assert!(simple_knot(true, collapse_simple_knot_rows));
    }

    /// The #17056 review case: degree 2 by 4, one clamped span by the double knot 0.5
    /// (3 x 7 net). The columns nonzero at 0.5 are 2 to 4; all are `P` except row 0's
    /// columns 3 and 4, `Q` and `R`, not collinear with `P`. Row 0's point on the iso line
    /// at the knot is `N_2 P + N_3 Q + N_4 R != P`, so the iso line
    /// `N_0(u) C + (N_1 + N_2)(u) P` is no point and there is no pole. The patch loop used
    /// to skip each column's first point, `(0, 3)` and `(0, 4)`, and reported one.
    /// `u_break` transposes the net, so the knot is in U.
    fn first_points_differ(u_break: bool) -> bool {
        const DOUBLE4: [f64; 12] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut across: Vec<[f64; 3]> = Vec::new();
        for i in 0..3 {
            for j in 0..7 {
                across.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        for i in 0..3 {
            for j in 2..5 {
                across[i * 7 + j] = [1.0, 3.0, 0.0];
            }
        }
        across[3] = [0.0, 3.0, 1.0];
        across[4] = [0.0, 4.0, 2.0];
        let s = if u_break {
            let mut pts = vec![[0.0; 3]; 21];
            for i in 0..3 {
                for j in 0..7 {
                    let p = across[i * 7 + j];
                    pts[j * 3 + i] = [p[1], p[0], p[2]];
                }
            }
            bspline(4, 2, &DOUBLE4, &BEZ2, &pts)
        } else {
            bspline(2, 4, &BEZ2, &DOUBLE4, &across)
        };
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
    }

    /// #17056 review: a span whose rows agree except at their first points
    /// is no pole, along V or U.
    #[test]
    fn a_patch_whose_first_points_differ_is_not_a_pole() {
        assert!(!first_points_differ(false));
        assert!(!first_points_differ(true));
    }

    #[test]
    fn a_zero_control_line_stride_returns_invalid_input() {
        let net = ControlPointNet {
            u_count: 2,
            v_count: 0,
            points: Vec::new(),
            weights: Vec::new(),
        };
        assert!(matches!(
            advancing_control_lines(&net, false),
            Err(SolidError::InvalidInput {
                operation: OP,
                reason: "control line stride is zero",
            })
        ));
    }

    #[test]
    fn refinement_refuses_an_end_knot_and_preserves_other_errors() {
        let surface = bspline(3, 3, &BEZ3, &BEZ3, &bicubic_points());
        let mut part = make_nurb(&Kernel::default(), &surface)
            .unwrap()
            .unwrap()
            .into_owned();
        let direction = SurfParamType::V;
        assert!(!insert_refinement_knots(&mut part, direction, &[0.0]).unwrap());
        let expected = part.insert_knots(direction, &[]).unwrap_err();
        let error = insert_refinement_knots(&mut part, direction, &[]).unwrap_err();
        assert_eq!(
            error.root_cause().nurbs_failure(),
            Some(&NurbsFailure::Input)
        );
        assert_eq!(error, expected);
    }

    #[test]
    fn an_interior_control_line_turn_is_retained_in_either_direction() {
        let k = Kernel::default();
        for along_u in [false, true] {
            let (nu, nv) = if along_u { (4, 3) } else { (3, 4) };
            let mut points = Vec::new();
            for u in 0..nu {
                for v in 0..nv {
                    let (row, column) = if along_u { (v, u) } else { (u, v) };
                    // The central line turns through 171.4°, yet each step
                    // advances along its chord. Across it the turn is only 168.6°.
                    let z = match (row, column) {
                        (1, 1) => 10.0,
                        (1, 2) => -10.0,
                        _ => 0.0,
                    };
                    points.push([f64::from(u), f64::from(v), z]);
                }
            }
            let surface = if along_u {
                bspline(3, 2, &BEZ3, &BEZ2, &points)
            } else {
                bspline(2, 3, &BEZ2, &BEZ3, &points)
            };
            let part = make_nurb(&k, &surface).unwrap().unwrap();
            let net = part.control_point_net().unwrap();
            assert!(grid_has_non_monotonic_points_to_rounding(
                &net.points,
                net.v_count,
                false,
                false
            )
            .unwrap());
            assert!(!certify_monotone_net(&part, &net).unwrap());
        }
    }

    #[test]
    fn boundary_control_polygon_can_reverse_on_a_monotone_curve() {
        let k = Kernel::default();
        // In v the last row is a cubic. For the first polygon the derivative
        // has positive minimum at its middle. The second truly turns back.
        for (ys, valid) in [([0.0, 0.6, 0.4, 1.0], true), ([0.0, 2.0, -1.0, 1.0], false)] {
            let points: Vec<_> = [0.0, 1.0]
                .into_iter()
                .flat_map(|x| {
                    let y = if x == 0.0 { [0.0, 0.3, 0.7, 1.0] } else { ys };
                    y.map(move |v| [x, v, 0.0])
                })
                .collect();
            let s = bspline(1, 3, &[0.0, 0.0, 1.0, 1.0], &BEZ3, &points);
            let part = make_nurb(&k, &s).unwrap().unwrap();
            let net = part.control_point_net().unwrap();
            assert!(grid_has_non_monotonic_points_to_rounding(
                &net.points,
                net.v_count,
                false,
                false
            )
            .unwrap());
            assert_eq!(certify_monotone_net(&part, &net).unwrap(), valid);
        }
    }

    #[test]
    fn b_spline_net_doubles_back() {
        let mut pts = bicubic_points();
        pts[2 * 4 + 1] = [0.2, 1.0, 0.0];
        pts[2 * 4 + 2] = [0.2, 2.0, 0.0];
        let s = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        expect(
            &s,
            2,
            &[(
                B_SPLINE_SURFACE_TYPE,
                5,
                "Bad NonMonotonic CPts",
                "SmBSplineSurface Control Net doubles back on itself probably making a self intersecting surface",
            )],
        );
    }

    /// The sphere of tangency-labs/solidcore#2560: radius 2.5 centred `(0, 0, 5) + t`,
    /// its net the net of the sphere at `(0, 0, 5)` moved through its homogeneous control
    /// points (`[x w + w t, w]`, as a rigid move of a record does). Dividing by `w` again
    /// rounds differently for `w = 1` and `w = sqrt(2) / 2`, so the Euclidean points of
    /// each collapsed pole row alternate by one ulp of the coordinate.
    fn sphere_moved_homogeneously(k: &Kernel, t: [f64; 3]) -> Surface {
        let build = |origin: Point3| {
            let d = Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0);
            let opts = SphereOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            };
            let s = Surface::from(Sphere::new(k, origin, X, Y, d, 2.5, opts).unwrap());
            s.kind_with_nurb(k).unwrap();
            s
        };
        let at_origin = build(Point3::new(0.0, 0.0, 5.0));
        let (nu, nv, cps) = b_spline_part(&at_origin).unwrap().control_points().unwrap();
        // the analytic sphere is built at the moved centre, so only the net carries the noise
        let mut moved = build(Point3::new(t[0], t[1], 5.0 + t[2]));
        let SurfaceKind::Sphere(sp) = moved.kind_mut() else {
            unreachable!("built as a sphere")
        };
        let b = sp.base_mut().base_mut();
        for i in 0..nu {
            for j in 0..nv {
                let p = cps[i * nv + j];
                let w = if p.w == NOW { 1.0 } else { p.w };
                let q = Point3::new(p.x + w * t[0], p.y + w * t[1], p.z + w * t[2]);
                b.set_control_point(ControlPointForm::HomogeneousRational, i, j, q, w)
                    .unwrap();
            }
        }
        moved
    }

    /// tangency-labs/solidcore#2560: a sphere's net has a collapsed row of control points
    /// at each pole, and consecutive points of a collapsed row are exactly equal, so test
    /// #5 passes over their zero-length steps. One ulp of noise along such a row is a
    /// zigzag whose steps reverse at every point. Past about 8192 mm from the origin one
    /// ulp is above `EFF_ZERO`, which is where upstream's absolute zero stops recognising
    /// such a step and the check reads a 180-degree turn at every point of the pole
    /// column. The step is noise: the row is collapsed to within one ulp, 1/2,750,000 of
    /// `SM_ZONE_TOL_3D`.
    #[test]
    fn issue_2560_one_ulp_noise_along_a_pole_row_is_not_a_reversal() {
        const T: [f64; 3] = [1.0e5, -7.0e4, 3.0e4];
        let k = Kernel::default();

        let moved = sphere_moved_homogeneously(&k, T);
        assert_eq!(
            failed_tests(&k, &moved),
            (true, vec![]),
            "the moved sphere's net is the sphere to rounding"
        );

        // at the origin the pole rows stay bit-identical, so the row has no steps at all
        let near = sphere_moved_homogeneously(&k, [0.0, 0.0, 0.0]);
        assert_eq!(failed_tests(&k, &near), (true, vec![]));
    }

    /// A net that really doubles back is still refused: its steps are far longer than the
    /// rounding of their own endpoints, so none of them is passed over
    /// (#2560; the planar G2 Setback patches of
    /// finding `blend.blend_corner--planar-g2-setback-patch-net-doubles-back`
    /// turn back between steps of 3.3e-2 and 5.3e-1).
    #[test]
    fn issue_2560_a_real_reversal_is_still_refused() {
        let mut pts = bicubic_points();
        pts[2 * 4 + 1] = [0.2, 1.0, 0.0];
        pts[2 * 4 + 2] = [0.2, 2.0, 0.0];
        let s = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        let k = Kernel::default();
        let (ok, failed) = failed_tests(&k, &s);
        assert!(!ok);
        assert_eq!(failed, vec![(B_SPLINE_SURFACE_TYPE, 5)], "{failed:?}");
    }

    /// [`fails_net_fold_test`] answers test #5 alone as the whole check runs it: the net that
    /// doubles back fails it, and the same net without the reversal passes it, as it passes the
    /// whole check.
    #[test]
    fn the_fold_test_agrees_with_test_5() {
        let k = Kernel::default();
        let plain = bspline(3, 3, &BEZ3, &BEZ3, &bicubic_points());
        assert_eq!(failed_tests(&k, &plain), (true, vec![]));
        assert!(!fails_net_fold_test(&k, &plain).unwrap());
        let mut pts = bicubic_points();
        pts[2 * 4 + 1] = [0.2, 1.0, 0.0];
        pts[2 * 4 + 2] = [0.2, 2.0, 0.0];
        let folded = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        assert!(fails_net_fold_test(&k, &folded).unwrap());
    }

    /// A grid whose one line walks `back` along x while its neighbour walks `straight`,
    /// laid out twice: down a column (row size 2, so no row holds two steps to compare)
    /// and along a row (two rows of four, so no column holds two). Only the pass along
    /// `back` can report a turn.
    fn one_line_grids(
        back: [f64; 4],
        straight: [f64; 4],
    ) -> [(&'static str, Vec<Point3>, usize); 2] {
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let col: Vec<Point3> = back
            .iter()
            .zip(straight.iter())
            .flat_map(|(&b, &s)| [p(b, 0.0), p(s, 1.0)])
            .collect();
        let row: Vec<Point3> = back
            .iter()
            .map(|&x| p(x, 0.0))
            .chain(straight.iter().map(|&x| p(x, 1.0)))
            .collect();
        [("column", col, 2), ("row", row, 4)]
    }

    /// A step within rounding carries no direction, so it may not become the step the
    /// next one is compared against: upstream replaces the last difference with the
    /// skipped one, which lets the step after it be skipped too and hides a reversal
    /// across the short step. Along `0, 1, 1 + one ulp, 0` the 180-degree turn is real
    /// and has to be refused, although upstream passes over it; a separator of 5e-7, far
    /// above the rounding of a coordinate of 1, is not passed over by either (#2560).
    #[test]
    fn issue_2560_a_reversal_after_a_step_of_rounding_is_refused() {
        // a plain monotonic neighbour, so only the doubling-back pass can fail
        const STRAIGHT: [f64; 4] = [0.0, 1.0, 2.0, 3.0];
        // a real reversal whose two long steps are separated by a short one
        let ulp: [f64; 4] = [0.0, 1.0, 1.0 + f64::EPSILON, 0.0];
        let micron: [f64; 4] = [0.0, 1.0, 1.0 + 5.0e-7, 0.0];

        for (separator, back, upstream_sees_it) in [("one ulp", ulp, false), ("5e-7", micron, true)]
        {
            for (what, points, row_size) in one_line_grids(back, STRAIGHT) {
                assert_eq!(
                    grid_has_non_monotonic_points(&points, row_size, false, false).unwrap(),
                    upstream_sees_it,
                    "{what}, separator {separator}: upstream carries a skipped step forward"
                );
                assert!(
                    grid_has_non_monotonic_points_to_rounding(&points, row_size, false, false)
                        .unwrap(),
                    "{what}, separator {separator}: a step of rounding may not replace the \
                     last step that had a direction"
                );
            }
        }
    }

    /// The bound is the rounding of the two points a step is between, so a reversal of
    /// real length is reported however short it is: 1e-7 mm, a tenth of the distance the
    /// check's own tests #2 and #3 take two points for coincident at, is refused both at
    /// the origin and at 1e5 mm from it, where one ulp of a coordinate is 1.5e-11 and the
    /// bound is 1.1e-10 (#2560; a bound fixed at `SM_ZONE_TOL_3D / 10` would accept it).
    #[test]
    fn issue_2560_a_reversal_of_a_tenth_of_a_micron_is_refused() {
        const STEP: f64 = 1.0e-7;

        for base in [0.0, 1.0e5] {
            let back = [base, base + STEP, base, base + STEP];
            let straight = [base, base + 1.0, base + 2.0, base + 3.0];
            for (what, points, row_size) in one_line_grids(back, straight) {
                assert!(
                    grid_has_non_monotonic_points_to_rounding(&points, row_size, false, false)
                        .unwrap(),
                    "{what} at {base}: a 1e-7 mm reversal is a reversal"
                );
            }
        }
    }

    /// A closed row's closing step — its last point back to its first — is the difference
    /// the walk starts with. Far from the origin that step can be pure rounding and still
    /// be longer than an absolute `SM_EFF_ZERO`, and then the seam of a plain triangle is
    /// reported: its three real steps turn by 90 and 45 degrees, and only the 1e-11
    /// closing step looks like a reversal against the first. The bound at these
    /// coordinates is 1.1e-10, so that step carries no direction and the seam is clean
    /// (#2560; the same fix as at a pole, in a closed row).
    #[test]
    fn issue_2560_a_closed_seam_step_of_rounding_is_not_a_reversal() {
        const B: f64 = 1.0e5;
        // above EFF_ZERO (1e-12), inside the bound at these coordinates (1.1e-10)
        const NOISE: f64 = 1.0e-11;

        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        // row 0 is the triangle, its closing step NOISE long; row 1 is a clean square, so
        // only the first row's seam can be reported (the columns hold one step each)
        let points = vec![
            p(B, 0.0),
            p(B - 1.0, 0.0),
            p(B - 1.0, 1.0),
            p(B - NOISE, 1.0e-13),
            p(B, 10.0),
            p(B + 1.0, 10.0),
            p(B + 1.0, 11.0),
            p(B, 11.0),
        ];

        // the grid's closed row is upstream's bClosedCol, the fourth argument
        assert!(
            grid_has_non_monotonic_points(&points, 4, false, true).unwrap(),
            "upstream reads a direction off the rounding-sized closing step"
        );
        assert!(
            !grid_has_non_monotonic_points_to_rounding(&points, 4, false, true).unwrap(),
            "the closing step is within the rounding of its own two points"
        );
    }

    /// Put the same closed line along rows and columns. The other direction has only
    /// one step, so it cannot account for either result.
    fn expect_closed_grid_line(line: &[Point3], absolute: bool, rounding: bool) {
        for closed_col in [false, true] {
            let lifted = |p: Point3| p + Vec3::new(0.0, 0.0, 10.0);
            let points: Vec<_> = if closed_col {
                line.iter().flat_map(|&p| [p, lifted(p)]).collect()
            } else {
                line.iter()
                    .copied()
                    .chain(line.iter().copied().map(lifted))
                    .collect()
            };
            let row_size = if closed_col { 2 } else { line.len() };
            assert_eq!(
                grid_has_non_monotonic_points(&points, row_size, closed_col, !closed_col).unwrap(),
                absolute,
                "absolute criterion, closed_col={closed_col}, line={line:?}"
            );
            assert_eq!(
                grid_has_non_monotonic_points_to_rounding(
                    &points,
                    row_size,
                    closed_col,
                    !closed_col
                )
                .unwrap(),
                rounding,
                "rounding criterion, closed_col={closed_col}, line={line:?}"
            );
        }
    }

    /// The only reversal is at (2, 0): the incoming step (1, 0) turns 180 degrees
    /// against the closing step (-2, 0). Every other turn is at most 135 degrees.
    #[test]
    fn issue_2683_closed_seam_reversal_is_found_from_every_start() {
        for base in [0.0, 1.0e5] {
            let p = |x, y| Point3::new(base + x, y, 0.0);
            let line = [p(0.0, 0.0), p(0.0, 1.0), p(1.0, 0.0), p(2.0, 0.0)];
            for reverse in [false, true] {
                let mut line = line.to_vec();
                if reverse {
                    line.reverse();
                }
                for _ in 0..line.len() {
                    expect_closed_grid_line(&line, true, true);
                    line.rotate_left(1);
                }
            }
        }
    }

    /// A repeated seam carries no direction. The rounding walk must compare the
    /// first and last real steps across it, even with repeated points at both ends.
    #[test]
    fn issue_2683_closed_seam_reversal_across_coincident_points_is_found() {
        let p = |x, y| Point3::new(x, y, 0.0);
        let coincident = vec![
            p(0.0, 0.0),
            p(0.0, 0.0),
            p(-1.0, 0.0),
            p(-1.0, 1.0),
            p(-2.0, 0.0),
            p(0.0, 0.0),
            p(0.0, 0.0),
        ];
        let rounding = vec![
            p(1.0e5, 0.0),
            p(1.0e5 + 1.0e-11, 0.0),
            p(1.0e5 - 1.0, 0.0),
            p(1.0e5 - 1.0, 1.0),
            p(1.0e5 - 2.0, 0.0),
            p(1.0e5 - 1.0e-11, 0.0),
            p(1.0e5, 0.0),
        ];
        for (line, absolute) in [(coincident, false), (rounding, true)] {
            for reverse in [false, true] {
                let mut line = line.clone();
                if reverse {
                    line.reverse();
                }
                for _ in 0..line.len() {
                    // The absolute criterion still skips pairs adjacent to a zero step.
                    expect_closed_grid_line(&line, absolute, true);
                    line.rotate_left(1);
                }
            }
        }
    }

    #[test]
    fn issue_2683_open_line_does_not_gain_a_closing_step() {
        let line = [O, Y, X, X * 2.0];
        let lifted = |p: Point3| p + Vec3::new(0.0, 0.0, 10.0);
        let rows: Vec<_> = line
            .into_iter()
            .chain(line.into_iter().map(lifted))
            .collect();
        let cols: Vec<_> = line.into_iter().flat_map(|p| [p, lifted(p)]).collect();
        for (points, row_size) in [(rows, 4), (cols, 2)] {
            assert!(!grid_has_non_monotonic_points(&points, row_size, false, false).unwrap());
            assert!(
                !grid_has_non_monotonic_points_to_rounding(&points, row_size, false, false)
                    .unwrap()
            );
        }
    }

    /// Completing the cycle must still accept a square, an entirely collapsed line
    /// and #2560's triangle whose closing step is only coordinate rounding.
    #[test]
    fn issue_2683_closed_lines_without_a_real_reversal_are_accepted() {
        let p = |x, y| Point3::new(x, y, 0.0);
        let square = vec![p(0.0, 0.0), p(0.0, 1.0), p(1.0, 1.0), p(1.0, 0.0)];
        let collapsed = vec![p(1.0e5, 0.0); 4];
        let noisy_seam = vec![
            p(1.0e5, 0.0),
            p(1.0e5 - 1.0, 0.0),
            p(1.0e5 - 1.0, 1.0),
            p(1.0e5 - 1.0e-11, 1.0e-13),
        ];
        for (mut line, absolute) in [(square, false), (collapsed, false), (noisy_seam, true)] {
            for _ in 0..line.len() {
                expect_closed_grid_line(&line, absolute, false);
                line.rotate_left(1);
            }
        }
    }

    #[test]
    fn plane_negative_scale() {
        let want = [(PLANE_TYPE, 3, "Scale", "m_vUVScale should be positive in X")];
        expect(&plane(-1.0), 2, &want);
        expect(&with_nurb(plane(-1.0)), 2, &want);
    }

    #[test]
    fn cone_negative_radius_puts_apex_inside() {
        let radius = (
            CONE_TYPE,
            0,
            "Bad Cone Radius",
            "TopRadius or BotRadius is negative. Both must be >= 0.0 to ensure the apex is not within the domain)",
        );
        let pole = (
            CONE_TYPE,
            6,
            "Bad Cone Pole",
            "Cone apex (where radius == 0.0) is within the Cone's AnalIvlV placing a pole on the surface interior.",
        );
        expect(&cone(-1.0), 2, &[radius, pole]);
        // SM_LEVEL_GIVEN skips the base classes' checks
        expect(&cone(-1.0), LEVEL_GIVEN, &[radius, pole]);
        // with the NURB form, the net through the apex also folds back
        let fold = (
            B_SPLINE_SURFACE_TYPE,
            5,
            "Bad NonMonotonic CPts",
            "SmBSplineSurface Control Net doubles back on itself probably making a self intersecting surface",
        );
        expect(&with_nurb(cone(-1.0)), 2, &[fold, radius, pole]);
    }

    /// The 200 rigid motions of #3386 with translations of up to `reach` per axis (the
    /// issue's generator, whose reach is 1000), each as the placement and per-axis scale
    /// `topology::brep::mirror::transform_matrix` hands a surface for the issue's
    /// row-vector matrix (a rotation about a random axis, then the translation).
    fn issue_3386_motions(reach: f64) -> Vec<(Axis2Placement, Vec3)> {
        let mut x: u64 = 12345;
        let mut rnd = || {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((x >> 11) as f64) / ((1u64 << 53) as f64)
        };
        (0..200)
            .map(|_| {
                let v = [rnd() - 0.5, rnd() - 0.5, rnd() - 0.5];
                let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                let d = v.map(|c| c / len);
                let (s, c) = det::sin_cos(rnd() * 6.0);
                let t = Vec3::new(rnd() * reach, rnd() * reach, rnd() * reach);
                let k = 1.0 - c;
                // the matrix's rows: the images of the x, y and z axes
                let row0 = Vec3::new(
                    c + d[0] * d[0] * k,
                    d[1] * d[0] * k + d[2] * s,
                    d[2] * d[0] * k - d[1] * s,
                );
                let row1 = Vec3::new(
                    d[0] * d[1] * k - d[2] * s,
                    c + d[1] * d[1] * k,
                    d[2] * d[1] * k + d[0] * s,
                );
                let row2 = Vec3::new(
                    d[0] * d[2] * k + d[1] * s,
                    d[1] * d[2] * k - d[0] * s,
                    c + d[2] * d[2] * k,
                );
                let place = Axis2Placement::new(t, row0 / row0.length(), row1 / row1.length());
                let scale = Vec3::new(row0.length(), row1.length(), row2.length());
                (place, scale)
            })
            .collect()
    }

    /// A pointed cone (base radius 5, apex at height 10) is valid after every rigid motion
    /// of #3386, and after the same motions moved 10, 100 and 1000 times as far. Two
    /// roundings grew with the distance moved: the generator's speed, which
    /// `Line::transform` takes as the difference of two moved points and the cone's
    /// transform kept, drifted from the 1/cos of the half angle that
    /// `Bad Cone Line Scale` checks (1.8e-11 at 1e5), and the apex parameter, from
    /// inverting the moved apex point on the moved line, fell inside the height domain
    /// that `Bad Cone Pole` checks (1.09e-12 inside at motion 14).
    #[test]
    fn a_rigid_motion_keeps_a_pointed_cone_apex_on_its_end() {
        let k = Kernel::default();
        for reach in [1.0e3, 1.0e4, 1.0e5, 1.0e6] {
            let mut bad = Vec::new();
            for (i, (place, scale)) in issue_3386_motions(reach).iter().enumerate() {
                let mut cone =
                    crate::primitive::api_primitives::create_cone_surface(&k, O, 5.0, 0.0, 10.0)
                        .unwrap();
                cone.transform(&k, place, Some(*scale)).unwrap();
                let (ok, failed) = failures(&Surface::from(cone), 2);
                if !ok {
                    bad.push((i, failed));
                }
            }
            assert!(
                bad.is_empty(),
                "reach {reach}: {} bad, first {:?}",
                bad.len(),
                bad.first()
            );
        }
    }

    /// A ring of radial width 2.65 a hair off flat (heights 1.3e-5 and 2.1e-5, a revolved
    /// line a few 1e-4 degrees off perpendicular to the axis) is a cone of half angle about
    /// 89.9997 degrees. Its generator scale, length/height, is right; only 1/cos of the
    /// half angle in degrees is rounded, by more than a relative `EFF_ZERO` of a scale of 2e5.
    #[test]
    fn nearly_flat_cone_passes_the_generator_scale_check() {
        for height in [1.3e-5, 2.1e-5] {
            let s = Surface::from(Cone::new_bounded(
                O,
                X,
                Y,
                1.0,
                1.0 + 2.65,
                0.0,
                360.0,
                height,
                false,
                false,
                false,
            ));
            assert_clean(&s);
        }
    }

    /// Radial width 2.65e10 over height 1e-6: the line scale is 2.65e16 but the half angle rounds
    /// to 90 degrees (1/cos 1.6e16), so the angle cannot represent the cone and test 5 refuses.
    #[test]
    fn cone_whose_angle_rounds_to_flat_is_refused() {
        let s = Surface::from(Cone::new_bounded(
            O,
            X,
            Y,
            1.0,
            1.0 + 2.65e10,
            0.0,
            360.0,
            1e-6,
            false,
            false,
            false,
        ));
        let (ok, failed) = failures(&s, 0);
        assert!(
            !ok && failed.iter().any(|f| (f.0, f.1) == (CONE_TYPE, 5)),
            "{failed:?}"
        );
    }

    /// Radial width 1000 over height 1000 * tan(1e-6 degrees): a consistent cone at 89.999999
    /// degrees, where the propagated tolerance is about 1e-7 of the scale, not a refusal.
    #[test]
    fn consistent_cone_at_89_999999_degrees_is_accepted() {
        let height = 1000.0 * det::tan((1e-6_f64).to_radians());
        let s = Surface::from(Cone::new_bounded(
            O,
            X,
            Y,
            1.0,
            1.0 + 1000.0,
            0.0,
            360.0,
            height,
            false,
            false,
            false,
        ));
        assert_clean(&s);
    }

    #[test]
    fn generator_scale_tolerance_still_refuses_a_wrong_scale() {
        let half_angle = det::atan2(2.65_f64, 1.3e-5);
        let scale = 1.0 / det::cos(half_angle);
        let tol = generator_scale_tolerance(scale, half_angle);
        // the rounding of the angle is covered ...
        assert!(tol > 1e-6 && tol < 1e-4, "{tol}");
        // ... a scale off by 1e-6 of itself, or by 1e-9 on a gentle cone, is not
        assert!(scale * 1e-6 > tol);
        let gentle = 0.3_f64;
        let tol = generator_scale_tolerance(1.0 / det::cos(gentle), gentle);
        assert!(1e-9 > tol, "{tol}");
    }

    #[test]
    fn revolution_of_a_tiny_generator() {
        let s = revolution([2.0, 0.0, 0.0], [2.0 + 1e-12, 0.0, 0.0]);
        expect(
            &s,
            2,
            &[(
                SURF_OF_REVOLUTION_TYPE,
                15,
                "Size",
                "Bad GenCurve length degenerates SurfOfRevolution to an approximate circular curve",
            )],
        );
    }

    #[test]
    fn sphere_domain_past_the_pole() {
        let d = Extent2d::from_bounds(0.0, -100.0, 360.0, 80.0);
        let opts = SphereOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        let s = Surface::from(Sphere::new(&Kernel::default(), O, X, Y, d, 2.0, opts).unwrap());
        expect(
            &s,
            2,
            &[(
                SPHERE_TYPE,
                4,
                "Included Singularity",
                "Analytic V Direction Domain places v=-90 pole within domain interior",
            )],
        );
    }

    /// A surface of extrusion of the quadratic arc through (0, 0, 0), (1, 1, 0),
    /// (2, 0, 0) along `vec`, over the generator's interval by `v`, with the origin
    /// `origin` (the generator point at `0.3` when `None`).
    fn extrusion(vec: Vec3, v: (f64, f64), origin: Option<Point3>) -> Surface {
        let k = Kernel::default();
        let pts = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(2.0, 0.0, 0.0, NOW),
        ];
        let arc = NlCurve::new(pts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(arc, 3, false));
        let origin = origin.unwrap_or_else(|| gen.evaluate_point(&k, 0.3).unwrap());
        let d = Extent2d::from_bounds(0.0, v.0, 1.0, v.1);
        Surface::from(SurfOfExtrusion::new(&k, gen, origin, vec, d, false).unwrap())
    }

    #[test]
    fn valid_extrusion_passes_at_every_level() {
        let s = extrusion(Vec3::new(0.0, 0.0, 1.0), (0.0, 2.0), None);
        assert_clean(&s);
        assert_clean(&with_nurb(s));
    }

    #[test]
    fn extrusion_without_extent() {
        let s = extrusion(Vec3::new(0.0, 0.0, 1.0), (1.0, 1.0), None);
        expect(
            &s,
            0,
            &[(
                SURF_OF_EXTRUSION_TYPE,
                3,
                "Analytic Y",
                "m_vAnalUVDomain YLength must be non-zero",
            )],
        );
    }

    #[test]
    fn extrusion_origin_off_the_generator() {
        let s = extrusion(
            Vec3::new(0.0, 0.0, 1.0),
            (0.0, 2.0),
            Some(Point3::new(5.0, 5.0, 5.0)),
        );
        expect(
            &s,
            0,
            &[(
                SURF_OF_EXTRUSION_TYPE,
                8,
                "Origin",
                "m_vOrigin is a point on m_pGenCurve",
            )],
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
