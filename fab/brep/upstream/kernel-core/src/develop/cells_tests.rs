
    use super::*;
    use crate::blend::fillet_section::certificate::NurbsCurve;
    use crate::blend::fillet_section::station::Nurbs;
    use crate::develop::DevelopFailure;
    use crate::kernel::Kernel;

    /// The knots of `half_cone()`'s surface (p = 2, q = 1, nu = 5, nv = 2). `parts` reads only the
    /// knots of the surface, so the control points are placeholders with weight 1.
    fn cn() -> Nurbs {
        let (nu, nv) = (5, 2);
        Nurbs {
            p: 2,
            q: 1,
            nu,
            nv,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw: (0..nu * nv).flat_map(|_| [0.0, 0.0, 0.0, 1.0]).collect(),
        }
    }

    /// A straight pcurve from `a` to `b` in the surface's parameters, over the span `[0, 1]`.
    fn line(a: (f64, f64), b: (f64, f64)) -> NurbsCurve {
        NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![a.0, a.1, 0.0, 1.0, b.0, b.1, 0.0, 1.0],
        }
    }

    fn run(pc: &NurbsCurve, piece: usize, t0: f64, t1: f64) -> Result<Vec<Part>> {
        let surface = cn();
        parts(
            &Kernel::default(),
            pc,
            piece,
            t0,
            t1,
            &surface,
            &every_cell(&surface),
        )
    }

    /// Every knot cell index pair of the surface, all taken as certified.
    fn every_cell(cn: &Nurbs) -> Vec<[usize; 2]> {
        (0..cn.nu)
            .flat_map(|ku| (0..cn.nv).map(move |kv| [ku, kv]))
            .collect()
    }

    /// A part on one cell: it reaches that cell's spans only.
    fn part(t0: f64, t1: f64, cell: Option<[usize; 2]>) -> Part {
        let reach = cell.map_or([[0, 0], [0, 0]], |[ku, kv]| [[ku, ku], [kv, kv]]);
        Part {
            t: [t0, t1],
            cell,
            reach,
        }
    }

    /// The knots of `half_cone_cut_in_v()`'s surface: v cut at 1/2 as well (q = 1, nv = 3).
    fn cn_cut() -> Nurbs {
        let (nu, nv) = (5, 3);
        Nurbs {
            p: 2,
            q: 1,
            nu,
            nv,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            v: vec![0.0, 0.0, 0.5, 1.0, 1.0],
            pw: (0..nu * nv).flat_map(|_| [0.0, 0.0, 0.0, 1.0]).collect(),
        }
    }

    #[test]
    fn a_curve_inside_one_cell_is_one_part() {
        let got = run(&line((0.1, 0.2), (0.9, 0.8)), 1, 0.0, 1.0).unwrap();
        assert_eq!(got, vec![part(0.0, 1.0, Some([2, 1]))]);
    }

    /// A curve along a shared knot takes the span of the one certified cell, not the lower one.
    #[test]
    fn a_curve_on_a_shared_knot_takes_the_certified_cell() {
        let surface = cn();
        let got = parts(
            &Kernel::default(),
            &line((1.0, 0.2), (1.0, 0.8)),
            1,
            0.0,
            1.0,
            &surface,
            &[[4, 1]],
        )
        .unwrap();
        assert_eq!(got, vec![part(0.0, 1.0, Some([4, 1]))]);
    }

    #[test]
    fn a_curve_ending_on_a_knot_line_is_in_the_closed_cell() {
        let left = run(&line((0.0, 0.5), (1.0, 0.5)), 1, 0.0, 1.0).unwrap();
        assert_eq!(left, vec![part(0.0, 1.0, Some([2, 1]))]);
        let right = run(&line((1.0, 0.5), (2.0, 0.5)), 1, 0.0, 1.0).unwrap();
        assert_eq!(right, vec![part(0.0, 1.0, Some([4, 1]))]);
    }

    #[test]
    fn a_curve_along_a_knot_line_is_in_the_lower_cell() {
        let got = run(&line((1.0, 0.0), (1.0, 1.0)), 1, 0.0, 1.0).unwrap();
        assert_eq!(got, vec![part(0.0, 1.0, Some([2, 1]))]);
    }

    #[test]
    fn a_crossing_leaves_a_sliver_between_its_cells() {
        let got = run(&line((0.5, 0.5), (1.5, 0.5)), 1, 0.0, 1.0).unwrap();
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got.first().map(|p| p.cell), Some(Some([2, 1])));
        assert_eq!(got.get(1).map(|p| p.cell), Some(None));
        assert_eq!(
            got.get(1).map(|p| p.reach),
            Some([[2, 4], [1, 1]]),
            "the sliver reaches both u spans"
        );
        assert_eq!(got.get(2).map(|p| p.cell), Some(Some([4, 1])));
        let [lo, hi] = got.get(1).map_or([f64::NAN, f64::NAN], |p| p.t);
        assert!(
            lo < 0.5 && 0.5 < hi && hi - lo <= 1e-12,
            "sliver [{lo}, {hi}]"
        );
        // The parts join end to end from 0 to 1.
        assert_eq!(got.first().map(|p| p.t[0]), Some(0.0));
        assert_eq!(got.last().map(|p| p.t[1]), Some(1.0));
        for pair in got.windows(2) {
            assert_eq!(pair[0].t[1], pair[1].t[0]);
        }
    }

    #[test]
    fn a_crossing_at_a_knot_corner_reaches_every_cell_about_it() {
        // The line crosses u = 1 and v = 1/2 at once, at t = 1/2: its sliver lies on any of the
        // four cells about the corner within rounding, so it reaches all four.
        let surface = cn_cut();
        let got = parts(
            &Kernel::default(),
            &line((0.5, 0.25), (1.5, 0.75)),
            1,
            0.0,
            1.0,
            &surface,
            &every_cell(&surface),
        )
        .unwrap();
        let sliver = got.iter().find(|p| p.cell.is_none()).expect("a sliver");
        assert!(sliver.t[0] < 0.5 && 0.5 < sliver.t[1], "{got:?}");
        assert_eq!(sliver.reach, [[2, 4], [1, 2]], "{got:?}");
        assert_eq!(got.first().and_then(|p| p.cell), Some([2, 1]));
        assert_eq!(got.last().and_then(|p| p.cell), Some([4, 2]));
    }

    #[test]
    fn a_curve_ending_on_the_last_knot_is_on_the_end_cell() {
        // Both end exactly on u = 2, the surface's last knot: on the surface, never refused for
        // the rounding of an enclosure that reaches past it.
        let straight = run(&line((1.5, 0.25), (2.0, 0.75)), 1, 0.0, 1.0).unwrap();
        assert_eq!(straight, vec![part(0.0, 1.0, Some([4, 1]))]);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: vec![
                1.5,
                0.5,
                0.0,
                1.0,
                1.75 * w,
                0.75 * w,
                0.0,
                w,
                2.0,
                0.5,
                0.0,
                1.0,
            ],
        };
        let got = run(&arc, 2, 0.0, 1.0).unwrap();
        assert_eq!(got, vec![part(0.0, 1.0, Some([4, 1]))]);
    }

    #[test]
    fn an_arc_inside_the_knots_with_its_middle_control_past_them_is_accepted() {
        // A quarter arc about (1.6, 0.5) of radius 0.35, bulging toward u = 2: it reaches u = 1.95,
        // inside the last knot 2, while its middle control lies at 1.6 + 0.35 sqrt 2 = 2.095, past
        // it. The curve is on the surface; its control hull is not.
        let (c, r) = (1.6, 0.35);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let d = r * w;
        let pc = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: vec![
                c + d,
                0.5 - d,
                0.0,
                1.0,
                (c + r / w) * w,
                0.5 * w,
                0.0,
                w,
                c + d,
                0.5 + d,
                0.0,
                1.0,
            ],
        };
        assert!(
            c + r / w > 2.0 && c + r < 2.0,
            "the fixture's middle control is past the end"
        );
        let got = run(&pc, 2, 0.0, 1.0).unwrap();
        assert_eq!(got, vec![part(0.0, 1.0, Some([4, 1]))]);
    }

    #[test]
    fn a_curve_past_the_knots_is_refused_not_extended() {
        // u runs from 2.5 to 3, past the surface's last knot 2: no cell holds it.
        let got = run(&line((2.5, 0.25), (3.0, 0.75)), 1, 0.0, 1.0);
        assert!(
            matches!(
                got.as_ref().map_err(|e| e.develop_failure().copied()),
                Err(Some(DevelopFailure::OffSurface { .. }))
            ),
            "{got:?}"
        );
    }

    #[test]
    fn a_curve_touching_a_knot_line_is_refused() {
        // u(t) = 0.5 + 2 t (1 - t) reaches the knot line u = 1 at t = 1/2 and turns back.
        let pc = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: vec![0.5, 0.2, 0.0, 1.0, 1.5, 0.5, 0.0, 1.0, 0.5, 0.8, 0.0, 1.0],
        };
        match run(&pc, 2, 0.0, 1.0) {
            Err(e) => assert!(
                matches!(e.develop_failure(), Some(DevelopFailure::KnotLine { .. })),
                "{e:?}"
            ),
            Ok(got) => panic!("a tangent to a knot line gave {got:?}"),
        }
    }

    #[test]
    fn a_rational_arc_inside_a_cell_is_one_part() {
        // A rational arc with weights 1, W, 1 (W = 2): its points stay within [0.2, 0.8]^2.
        let w = 2.0;
        let pc = NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: vec![
                0.2,
                0.2,
                0.0,
                1.0,
                0.8 * w,
                0.2 * w,
                0.0,
                w,
                0.8,
                0.8,
                0.0,
                1.0,
            ],
        };
        let got = run(&pc, 2, 0.0, 1.0).unwrap();
        assert_eq!(got, vec![part(0.0, 1.0, Some([2, 1]))]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
