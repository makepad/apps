
    use super::*;

    /// The straight segment from `a` to `z` in the plane `z = 0` as a degree 1 curve on
    /// `[0, 1]`.
    fn segment(a: [f64; 2], z: [f64; 2]) -> NurbsCurve {
        NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![a[0], a[1], 0.0, 1.0, z[0], z[1], 0.0, 1.0],
        }
    }

    /// A rational quadratic on `[0, 1]` in the plane `z = 0` through the control points
    /// `c` with the weights `w`.
    fn quadratic(c: [[f64; 2]; 3], w: [f64; 3]) -> NurbsCurve {
        let mut pw = Vec::new();
        for (p, w) in c.iter().zip(w) {
            pw.extend_from_slice(&[p[0] * w, p[1] * w, 0.0, w]);
        }
        NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw,
        }
    }

    fn whole(c: &NurbsCurve) -> LoopPiece<'_> {
        LoopPiece {
            curve: c,
            forwards: true,
            range: [0.0, 1.0],
        }
    }

    /// A square seen along z decides positive counter-clockwise and negative clockwise, and
    /// its centroid is its middle, far from the origin too; seen along x it has no area.
    #[test]
    fn a_square_decides_both_ways_and_finds_its_middle() {
        let k = Kernel::default();
        for o in [0.0, 1e6] {
            let c = [[o, o], [o + 4.0, o], [o + 4.0, o + 4.0], [o, o + 4.0]];
            let sides: Vec<NurbsCurve> = (0..4).map(|i| segment(c[i], c[(i + 1) % 4])).collect();
            let ccw = vec![sides.iter().map(whole).collect::<Vec<_>>()];
            assert_eq!(
                projected_area_sign(&k, &ccw, CoordinatePlane::Xy, 0.0, |_| CELL_BUDGET).unwrap(),
                Some(true)
            );
            let cw = vec![sides
                .iter()
                .rev()
                .map(|s| LoopPiece {
                    forwards: false,
                    ..whole(s)
                })
                .collect::<Vec<_>>()];
            assert_eq!(
                projected_area_sign(&k, &cw, CoordinatePlane::Xy, 0.0, |_| CELL_BUDGET).unwrap(),
                Some(false)
            );
            // (its points' rounding counted, a centroid at 1e6 is enclosed to some 1e-9 of it)
            let width = 1e-9 * (1.0 + o);
            let centre = projected_centroid(&k, &ccw, CoordinatePlane::Xy, width).unwrap();
            let ([x, y], _) = centre.expect("a centroid");
            assert!(
                (x - (o + 2.0)).abs() < width && (y - (o + 2.0)).abs() < width,
                "{centre:?}"
            );
            assert_eq!(
                projected_area_sign(&k, &ccw, CoordinatePlane::Yz, 0.0, |_| CELL_BUDGET).unwrap(),
                None
            );
        }
    }

    /// A piece's range cuts its curve: the lower half of a segment from (0, 0) to (8, 0)
    /// closes a triangle with (4, 4) of area 8, centroid (8/3, 4/3).
    #[test]
    fn a_range_takes_part_of_its_curve() {
        let k = Kernel::default();
        let base = segment([0.0, 0.0], [8.0, 0.0]);
        let up = segment([4.0, 0.0], [4.0, 4.0]);
        let back = segment([4.0, 4.0], [0.0, 0.0]);
        let tri = vec![vec![
            LoopPiece {
                range: [0.0, 0.5],
                ..whole(&base)
            },
            whole(&up),
            whole(&back),
        ]];
        let m = enclose_loop_moments(
            &k,
            &tri,
            CoordinatePlane::Xy,
            (true, ORDER),
            |_| CELL_BUDGET,
            |m| m.area.hi - m.area.lo < 1e-9,
        )
        .unwrap()
        .expect("an enclosure");
        assert!(m.area.lo <= 8.0 && 8.0 <= m.area.hi, "{m:?}");
        let ([x, y], r) = projected_centroid(&k, &tri, CoordinatePlane::Xy, 1e-9)
            .unwrap()
            .expect("a centroid");
        assert!(r <= 1e-9, "{r}");
        assert!(
            (x - 8.0 / 3.0).abs() < 1e-9 && (y - 4.0 / 3.0).abs() < 1e-9,
            "{x} {y}"
        );
    }

    /// The half disc bounded by two quarter circles of steep rational weights
    /// (`[1, 1e5 / sqrt 2, 1e10]`: almost all of each arc is in the end of its parameter
    /// range) and two lines through (0, 0.5) (#27489's review). Its area is `pi - 1` and its
    /// centroid `(0, 0.544766)`; eight Gauss points a half span give a twice-area of -0.988
    /// and a centroid of `(0.0014, 0.166)`. The enclosure decides it counter-clockwise and
    /// finds the closed form.
    #[test]
    fn steep_weights_are_enclosed_not_sampled() {
        let k = Kernel::default();
        let w = [1.0, 1e5 * std::f64::consts::FRAC_1_SQRT_2, 1e10];
        let right = quadratic([[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], w);
        let left = quadratic([[0.0, 1.0], [-1.0, 1.0], [-1.0, 0.0]], w);
        let down = segment([-1.0, 0.0], [0.0, 0.5]);
        let across = segment([0.0, 0.5], [1.0, 0.0]);
        let region = vec![vec![
            whole(&right),
            whole(&left),
            whole(&down),
            whole(&across),
        ]];
        // the region the arcs and the lines bound: the half disc less the triangle under
        // the lines, area pi/2 - 1/2; its moment about the x axis 2/3 - 1/12
        let area = std::f64::consts::FRAC_PI_2 - 0.5;
        let cy = (2.0 / 3.0 - 1.0 / 12.0) / area;
        assert_eq!(
            projected_area_sign(&k, &region, CoordinatePlane::Xy, 0.0, |_| CELL_BUDGET).unwrap(),
            Some(true)
        );
        let ([x, y], _) = projected_centroid(&k, &region, CoordinatePlane::Xy, 1e-9)
            .unwrap()
            .expect("a centroid");
        assert!(
            x.abs() < 1e-9 && (y - cy).abs() < 1e-9,
            "({x}, {y}) vs (0, {cy})"
        );
    }

    /// The loop of #27489's review: a rational quadratic arc from (1, 0) to (0, 1) whose
    /// weights `[1, 1e-5 / sqrt 2, 1e-10]` put most of its turn in the last 1e-3 of its
    /// range, closed by lines through (0.7, 0.7). It runs counter-clockwise (twice its area
    /// is `pi/2 - 1.4`); eight Gauss points on the span and its halves agree on about -0.4.
    /// The enclosure decides it counter-clockwise.
    #[test]
    fn an_arc_turning_at_its_end_is_not_taken_clockwise() {
        let k = Kernel::default();
        let arc = quadratic(
            [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            [1.0, 1e-5 * std::f64::consts::FRAC_1_SQRT_2, 1e-10],
        );
        let back = segment([0.0, 1.0], [0.7, 0.7]);
        let out = segment([0.7, 0.7], [1.0, 0.0]);
        let region = vec![vec![whole(&arc), whole(&back), whole(&out)]];
        assert_eq!(
            projected_area_sign(&k, &region, CoordinatePlane::Xy, 0.0, |_| CELL_BUDGET).unwrap(),
            Some(true)
        );
        // past the bisections a caller with a quicker way allows (61 cells from 3): left to it
        assert_eq!(
            projected_area_sign(&k, &region, CoordinatePlane::Xy, 0.0, sign_cuts).unwrap(),
            None
        );
    }

    /// A floor keeps a sliver undecided: the triangle (0, 0), (1, 0), (1, 1e-6) of area 5e-7
    /// decides with no floor and not with a floor of 1e-6.
    #[test]
    fn a_floor_leaves_a_sliver_undecided() {
        let k = Kernel::default();
        let c = [[0.0, 0.0], [1.0, 0.0], [1.0, 1e-6]];
        let sides: Vec<NurbsCurve> = (0..3).map(|i| segment(c[i], c[(i + 1) % 3])).collect();
        let sliver = vec![sides.iter().map(whole).collect::<Vec<_>>()];
        assert_eq!(
            projected_area_sign(&k, &sliver, CoordinatePlane::Xy, 0.0, |_| CELL_BUDGET).unwrap(),
            Some(true)
        );
        assert_eq!(
            projected_area_sign(&k, &sliver, CoordinatePlane::Xy, 1e-6, |_| CELL_BUDGET).unwrap(),
            None
        );
    }

    /// A loop of lines is enclosed exactly on its first cells, so one whose area its floor
    /// leaves undecided is given up at once, not cut until the budget is spent (#27489: a lid's
    /// faces took 18 ms each).
    #[test]
    fn exact_cells_are_not_cut() {
        let k = Kernel::default();
        let c = [[0.0, 0.0], [1.0, 0.0], [1.0, 1e-6]];
        let sides: Vec<NurbsCurve> = (0..3).map(|i| segment(c[i], c[(i + 1) % 3])).collect();
        let sliver = vec![sides.iter().map(whole).collect::<Vec<_>>()];
        let asked = std::cell::Cell::new(0);
        let m = enclose_loop_moments(
            &k,
            &sliver,
            CoordinatePlane::Xy,
            (false, SIGN_ORDER),
            |_| CELL_BUDGET,
            |m| {
                asked.set(asked.get() + 1);
                m.area.lo > 1e-6
            },
        )
        .unwrap();
        assert!(m.is_none());
        assert_eq!(asked.get(), 1);
    }

    /// A piece's length is bounded on its range: the segment of a line held over
    /// `[-1e6, 1e6]` (its points 1e6 out) on `[0, 1]` is 1 long, not 2e6.
    #[test]
    fn a_piece_on_little_of_a_long_curve_counts_what_it_covers() {
        let line = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![-1e6, -1e6, 1e6, 1e6],
            pw: vec![-1e6, 0.0, 0.0, 1.0, 1e6, 0.0, 0.0, 1.0],
        };
        let piece = LoopPiece {
            curve: &line,
            forwards: true,
            range: [0.0, 1.0],
        };
        let length = pieces_length(&[vec![piece]]).unwrap().expect("a length");
        assert!((length - 1.0).abs() < 1e-9, "{length}");
        // the whole curve, by its control polygon
        let all = LoopPiece {
            range: [-1e6, 1e6],
            ..piece
        };
        let length = pieces_length(&[vec![all]]).unwrap().expect("a length");
        assert!((length - 2e6).abs() < 1e-3, "{length}");
    }

    /// The plane a normal faces.
    #[test]
    fn a_normal_faces_its_largest_axis() {
        assert_eq!(
            CoordinatePlane::facing([0.1, -0.2, 0.9]),
            Some(CoordinatePlane::Xy)
        );
        assert_eq!(
            CoordinatePlane::facing([-0.9, 0.2, 0.1]),
            Some(CoordinatePlane::Yz)
        );
        assert_eq!(
            CoordinatePlane::facing([0.1, 0.9, 0.2]),
            Some(CoordinatePlane::Zx)
        );
        assert_eq!(CoordinatePlane::facing([0.0; 3]), None);
        assert_eq!(CoordinatePlane::facing([f64::NAN, 1.0, 0.0]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
