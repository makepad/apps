
    use super::super::moves::Moves;
    use super::super::planar::Plane;
    use super::super::Motion;
    use super::*;
    use crate::math::det;
    use core::f64::consts::TAU;

    const PLANE: Plane = Plane {
        origin: [0.0; 3],
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
    };
    /// A square turned a whole turn about the origin, 1 from it, sweeps the ring from 1 to
    /// `√10`.
    const SQUARE: [P2; 4] = [[1.0, -1.0], [3.0, -1.0], [3.0, 1.0], [1.0, 1.0]];

    /// A circle about `c` as chords no further than `1e-9 r` from it, counter-clockwise or, for
    /// a radius below nothing, clockwise.
    fn circle(c: P2, r: f64) -> Vec<Seg> {
        let n = 1 << 16;
        let at = |k: i32| {
            let a = TAU * f64::from(k % n) / f64::from(n) * r.signum();
            [c[0] + r.abs() * det::cos(a), c[1] + r.abs() * det::sin(a)]
        };
        (0..n).map(|k| Seg::Line(at(k), at(k + 1))).collect()
    }

    fn shown_for(polygon: &[P2], loops: &[Vec<Seg>]) -> bool {
        let moves = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: TAU,
            }],
        };
        let grid: Vec<f64> = (0..=24).map(|k| f64::from(k) / 24.0).collect();
        let moves = moves.rigid().unwrap();
        let flat = Flat::new(&moves, PLANE);
        let limits = Limits {
            near: 1e-5,
            speck: 1e-7,
        };
        bounds_swept(
            &mut Cover::of(&flat, polygon, &grid),
            polygon,
            loops,
            &grid,
            limits,
        )
    }

    /// The ring is shown to be what the square sweeps.
    #[test]
    fn the_region_swept_is_shown() {
        let outer = 10f64.sqrt();
        assert!(shown_for(
            &SQUARE,
            &[circle([0.0; 2], outer), circle([0.0; 2], -1.0)]
        ));
    }

    /// The ring with its hole filled in, with one more hole (as small as a thousandth), with
    /// either circle out by three times the distance allowed either way, with a loop turned
    /// round, or with nothing at all is not shown.
    #[test]
    fn a_region_not_the_one_swept_is_not_shown() {
        let outer = 10f64.sqrt();
        let ring = |r: f64, h: f64| vec![circle([0.0; 2], r), circle([0.0; 2], h)];
        let mut holed = ring(outer, -1.0);
        holed.push(circle([2.0, 0.0], -1e-3));
        for (what, loops) in [
            ("filled in", vec![circle([0.0; 2], outer)]),
            ("one more hole", holed),
            ("wide", ring(outer + 3e-5, -1.0)),
            ("narrow", ring(outer - 3e-5, -1.0)),
            ("a wide hole", ring(outer, -1.0 - 3e-5)),
            ("a narrow hole", ring(outer, -1.0 + 3e-5)),
            ("a hole the wrong way round", ring(outer, 1.0)),
            ("inside out", ring(-outer, 1.0)),
            ("nothing", Vec::new()),
        ] {
            assert!(!shown_for(&SQUARE, &loops), "{what}");
        }
    }

    /// A square `d` from the origin leaves a hole of radius `d`. Filled in, the region is shown
    /// only for a hole no larger than a speck: one the square's own edge turns about (`d` = 0,
    /// the origin never inside the square, always on its edge), and one far under it.
    #[test]
    fn only_a_speck_may_be_filled_in() {
        for (d, passes) in [
            (0.0f64, true),
            (1e-9, true),
            (1e-7, false),
            (1e-6, false),
            (1e-4, false),
        ] {
            let square = [[d, -1.0], [d + 2.0, -1.0], [d + 2.0, 1.0], [d, 1.0]];
            let outer = ((d + 2.0) * (d + 2.0) + 1.0).sqrt();
            let filled = [circle([0.0; 2], outer)];
            assert_eq!(shown_for(&square, &filled), passes, "{d}");
        }
    }

    /// A block `[-1, 1] × [0, 3]` with a slot `2g` wide and `deep` deep in its top, slid 1
    /// along the slot, sweeps `[-1, 1] × [0, 4]` less a slit `2g` wide from `y = 4 - deep` to 4.
    /// With `near` 1e-5, `g` 2.5e-6 and `deep` 8e-6 the slit is under `2 near` wide and all of it
    /// lies within `7/8 near` of the top side, so the plain rectangle is shown. Half as far, the
    /// slit's walls below `y = 4 - 4.4e-6` lie further than that from the rectangle and are never
    /// inside: the closed slit is found there.
    #[test]
    fn a_slit_the_loops_closed_is_found() {
        let (g, deep, near, speck) = (2.5e-6, 8e-6, 1e-5, 1e-7);
        let block = [
            [-1.0, 0.0],
            [1.0, 0.0],
            [1.0, 3.0],
            [g, 3.0],
            [g, 3.0 - deep],
            [-g, 3.0 - deep],
            [-g, 3.0],
            [-1.0, 3.0],
        ];
        let moves = Moves {
            steps: vec![Motion::Slide {
                by: [0.0, 1.0, 0.0],
            }],
        }
        .rigid()
        .unwrap();
        let grid: Vec<f64> = (0..=8).map(|k| f64::from(k) / 8.0).collect();
        let flat = Flat::new(&moves, PLANE);
        let mut cover = Cover::of(&flat, &block, &grid);
        let filled = [closed(&[[-1.0, 0.0], [1.0, 0.0], [1.0, 4.0], [-1.0, 4.0]])];
        let limits = Limits { near, speck };
        assert!(bounds_swept(&mut cover, &block, &filled, &grid, limits));
        let tight = Limits {
            near: 0.5 * near,
            speck,
        };
        let (at, all) = left_inside(&mut cover, &block, &filled, &grid, tight);
        assert!(all && !at.is_empty());
        for p in at {
            assert!(p[0].abs() <= g + speck, "{p:?}");
            assert!(p[1] >= 4.0 - deep - speck && p[1] <= 4.0, "{p:?}");
        }
    }

    /// Every point of a cubic is within the distance asked of its chords.
    #[test]
    fn a_cubic_s_chords_lie_within_what_is_asked() {
        let c = [[0.0, 0.0], [1.0, 2.0], [3.0, -2.0], [4.0, 0.5]];
        for within in [1e-2, 1e-4, 1e-6] {
            let mut chords = Vec::new();
            flattened(&c, within, &mut chords).unwrap();
            for k in 0..=1000 {
                let u = f64::from(k) / 1000.0;
                let v = 1.0 - u;
                let w = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
                let mut p = [0.0; 2];
                for (w, q) in w.iter().zip(&c) {
                    p = [p[0] + w * q[0], p[1] + w * q[1]];
                }
                let far = chords
                    .iter()
                    .map(|s| to_segment(p, *s))
                    .fold(f64::INFINITY, f64::min);
                assert!(far <= within * (1.0 + 1e-9), "{within} {u} {far}");
            }
        }
    }

    /// One motion of a section, and what it sweeps as built.
    struct Case {
        name: &'static str,
        moves: Moves,
        polygon: Vec<P2>,
        /// The motion's size, its tolerance 1e-7 of it.
        size: f64,
    }

    /// Shapes whose parts are `size` across: a bar turned round with a hole left, a triangle
    /// turned while it slides with two holes left, a planet carrier's square, and a bar turned
    /// a quarter while it slides (no hole, straight pieces and corners).
    fn cases(size: f64) -> Vec<Case> {
        let z = [0.0, 0.0, 1.0];
        let turn = |x: f64, y: f64, angle: f64| Motion::Turn {
            point: [x * size, y * size, 0.0],
            axis: z,
            angle,
        };
        let slide = |x: f64, y: f64| Motion::Slide {
            by: [x * size, y * size, 0.0],
        };
        let of = |name, steps, corners: &[P2], far: f64| Case {
            name,
            moves: Moves { steps },
            polygon: corners.iter().map(|p| [p[0] * size, p[1] * size]).collect(),
            size: far * size,
        };
        let square = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        vec![
            of("ring", vec![turn(-0.7, 0.0, TAU)], &square, 2.0),
            of(
                "two holes",
                vec![turn(-1.1, 0.0, 1.5 * TAU), slide(4.0, 1.0)],
                &[[-0.5, -0.3], [0.5, -0.3], [0.0, 0.5]],
                4.0,
            ),
            of(
                "carrier",
                vec![turn(0.0, 0.0, -3.0 * TAU), turn(-2.5, 0.0, TAU)],
                &square,
                5.0,
            ),
            of("slid square", vec![slide(3.0, 2.0)], &square, 4.0),
            of(
                "slid bar",
                vec![turn(0.0, 0.0, 0.25 * TAU), slide(3.0, 0.5)],
                &square,
                3.0,
            ),
        ]
    }

    /// The loop as chords, `within` of it.
    fn chorded(lp: &[Seg], within: f64) -> Vec<P2> {
        let mut out = Vec::new();
        for s in lp {
            match *s {
                Seg::Line(a, b) => out.push([a, b]),
                Seg::Cubic(c) => flattened(&c, within, &mut out).unwrap(),
            }
        }
        out.iter().map(|c| c[0]).collect()
    }

    fn closed(p: &[P2]) -> Vec<Seg> {
        (0..p.len())
            .map(|k| Seg::Line(p[k], p[(k + 1) % p.len()]))
            .collect()
    }

    /// A fin `tall` and `wide` out of the loop's right (or, `tall` below nothing, a slit in from
    /// it) on its `k`th chord.
    fn finned(p: &[P2], k: usize, tall: f64, wide: f64) -> Vec<Seg> {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        let e = sub2(b, a);
        let l = len2(e);
        let (e, n) = ([e[0] / l, e[1] / l], [e[1] / l, -e[0] / l]);
        let m = mid2(a, b);
        let at = |x: f64, y: f64| [m[0] + e[0] * x + n[0] * y, m[1] + e[1] * x + n[1] * y];
        let w = 0.5 * wide.min(0.8 * l);
        let mut q = p[..=k].to_vec();
        q.extend([at(-w, 0.0), at(-w, tall), at(w, tall), at(w, 0.0)]);
        q.extend_from_slice(&p[k + 1..]);
        closed(&q)
    }

    /// `loops` with the `i`th in place of what it was.
    fn with(loops: &[Vec<Seg>], i: usize, lp: Vec<Seg>) -> Vec<Vec<Seg>> {
        let mut out = loops.to_vec();
        out[i] = lp;
        out
    }

    /// A small circle about `c`, clockwise for a radius below nothing.
    fn dot_at(c: P2, r: f64) -> Vec<Seg> {
        let at = |k: i32| {
            let a = TAU * f64::from(k) / 64.0 * r.signum();
            [c[0] + r.abs() * det::cos(a), c[1] + r.abs() * det::sin(a)]
        };
        closed(&(0..64).map(at).collect::<Vec<_>>())
    }

    /// A case as built: its loops, the distance they are shown to and a point well inside.
    struct Built<'c> {
        loops: &'c [Vec<Seg>],
        /// The motion's size.
        size: f64,
        near: f64,
        inside: P2,
    }

    /// The faults made of `loops`, built for what `polygon` sweeps, that the check lets through.
    /// The loops themselves are to be shown.
    fn let_through(
        flat: &Flat<'_>,
        polygon: &[P2],
        grid: &[f64],
        (loops, size): (&[Vec<Seg>], f64),
        faults: Faults,
    ) -> Vec<String> {
        let near = 20.0 * 1e-7 * size;
        let limits = Limits { near, speck: 1e-7 };
        let mut cover = Cover::of(flat, polygon, grid);
        let mut shown = |loops: &[Vec<Seg>]| bounds_swept(&mut cover, polygon, loops, grid, limits);
        assert!(shown(loops), "right, not shown");
        let built = Built {
            loops,
            size,
            near,
            inside: flat.at([0.0, 0.0], 0.5),
        };
        let wrong = faults(&built);
        assert!(!wrong.is_empty());
        wrong
            .into_iter()
            .filter_map(|(what, loops)| shown(&loops).then_some(what))
            .collect()
    }

    /// Each of `names`' shapes, parts 10 across and 1000 across, is built and its loops shown
    /// right; every wrong region `faults` makes of them is handed to the check and not shown.
    fn all_refused(names: &[&str], faults: Faults) {
        for size in [10.0, 1000.0] {
            for case in cases(size).iter().filter(|c| names.contains(&c.name)) {
                let (loops, _) = super::super::planar::region_loops(
                    &case.moves,
                    PLANE,
                    &case.polygon,
                    1e-7 * case.size,
                )
                .unwrap();
                let moves = case.moves.rigid().unwrap();
                let flat = Flat::new(&moves, PLANE);
                let grid: Vec<f64> = (0..=96).map(|k| f64::from(k) / 96.0).collect();
                let passed = let_through(&flat, &case.polygon, &grid, (&loops, case.size), faults);
                assert!(passed.is_empty(), "{} {size}: {passed:#?}", case.name);
            }
        }
    }

    type Faults = fn(&Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)>;

    fn loop_faults(b: &Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)> {
        let mut out = Vec::new();
        for i in 0..b.loops.len() {
            let mut without = b.loops.to_vec();
            let lp = without.remove(i);
            out.push((format!("loop {i} missing"), without));
            let mut twice = b.loops.to_vec();
            twice.push(lp);
            out.push((format!("loop {i} twice"), twice));
        }
        out
    }

    fn extra_faults(b: &Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)> {
        let size = b.size;
        let away = [b.inside[0] + 20.0 * size, b.inside[1]];
        let mut out = Vec::new();
        for r in [0.3 * b.near, 3.0 * b.near, 0.02 * size] {
            for (what, c, r) in [
                ("hole", b.inside, -r),
                ("island inside", b.inside, r),
                ("island outside", away, r),
            ] {
                let mut more = b.loops.to_vec();
                more.push(dot_at(c, r));
                out.push((format!("{what} of radius {r:e}"), more));
            }
        }
        out
    }

    fn moved_faults(b: &Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)> {
        let mut out = Vec::new();
        for (i, lp) in b.loops.iter().enumerate() {
            let p = chorded(lp, 0.01 * b.near);
            for d in [[1.1, 0.0], [0.0, -1.1]] {
                let by = [d[0] * b.near, d[1] * b.near];
                let moved: Vec<P2> = p.iter().map(|q| [q[0] + by[0], q[1] + by[1]]).collect();
                out.push((
                    format!("loop {i} by {d:?}"),
                    with(b.loops, i, closed(&moved)),
                ));
            }
        }
        out
    }

    fn piece_faults(b: &Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)> {
        let mut out = Vec::new();
        for (i, lp) in b.loops.iter().enumerate() {
            let long = |k: &usize| {
                let c = super::super::arrange::cubic(&lp[*k]);
                len2(sub2(c[3], c[0]))
            };
            let mut order: Vec<usize> = (0..lp.len()).collect();
            order.sort_by(|a, b| long(a).total_cmp(&long(b)));
            for k in [order[0], order[lp.len() / 2], order[lp.len() - 1]] {
                let mut l = lp.clone();
                l.remove(k);
                out.push((format!("loop {i} without {k}"), with(b.loops, i, l)));
                let mut l = lp.clone();
                l.insert(k, lp[k]);
                out.push((format!("loop {i}, {k} twice"), with(b.loops, i, l.clone())));
                let c = super::super::arrange::cubic(&lp[k]);
                l.insert(k + 1, Seg::Cubic([c[3], c[2], c[1], c[0]]));
                out.push((format!("loop {i}, {k} and back"), with(b.loops, i, l)));
            }
        }
        out
    }

    fn fin_faults(b: &Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)> {
        let mut out = Vec::new();
        for (i, lp) in b.loops.iter().enumerate() {
            let p = chorded(lp, 0.01 * b.near);
            let n = p.len();
            let turn = |k: usize| {
                let (d, e) = (sub2(p[k], p[(k + n - 1) % n]), sub2(p[(k + 1) % n], p[k]));
                (d[0] * e[0] + d[1] * e[1]) / (len2(d) * len2(e))
            };
            let corner = (0..n).min_by(|a, b| turn(*a).total_cmp(&turn(*b))).unwrap();
            let long = 0.0125 * b.size;
            for (place, k) in [("corner", corner), ("seam", 0)] {
                for tall in [1.3 * b.near, long, -4.5 * b.near, -long] {
                    for wide in [0.01, 1.9, 5.0] {
                        out.push((
                            format!("loop {i} at its {place}: {tall:e} by {wide}"),
                            with(b.loops, i, finned(&p, k, tall, wide * b.near)),
                        ));
                    }
                }
            }
        }
        out
    }

    /// Each loop cut right across into two: a slit through the region from side to side (of an
    /// outer loop), or a bridge right over a hole (of a hole's).
    fn cut_faults(b: &Built<'_>) -> Vec<(String, Vec<Vec<Seg>>)> {
        let mut out = Vec::new();
        for (i, lp) in b.loops.iter().enumerate() {
            let p = chorded(lp, 0.01 * b.near);
            let (n, half) = (p.len(), p.len() / 2);
            for from in [0, n / 5] {
                let q: Vec<P2> = (0..n).map(|k| p[(k + from) % n]).collect();
                let e = sub2(q[half], q[0]);
                let l = len2(e);
                for wide in [0.0, 0.5, 1.5] {
                    // the second half set back from the cut, on its own side of it
                    let w = wide * b.near / l;
                    let by = [e[1] * w, -e[0] * w];
                    let one = q[..=half].to_vec();
                    let mut two = q[half..].to_vec();
                    two.push(q[0]);
                    let last = two.len() - 1;
                    let off = |c: P2| [c[0] + by[0], c[1] + by[1]];
                    let back = |c: P2| [c[0] - by[0], c[1] - by[1]];
                    for (way, a, z) in [
                        ("one way", off(two[0]), off(two[last])),
                        ("the other", back(two[0]), back(two[last])),
                    ] {
                        let mut two = two.clone();
                        two[0] = a;
                        two[last] = z;
                        let mut loops = with(b.loops, i, closed(&one));
                        loops.push(closed(&two));
                        out.push((format!("loop {i} cut at {from}, {wide} {way}"), loops));
                    }
                }
            }
        }
        out
    }

    const SHAPES: [&str; 5] = ["ring", "two holes", "carrier", "slid square", "slid bar"];

    /// A loop missing (a hole filled in, or the outside gone), and a loop taken twice.
    #[test]
    fn a_loop_missing_or_twice_is_not_shown() {
        all_refused(&SHAPES, loop_faults);
    }

    /// A hole that is not there, a loose island outside, and one inside, each from a third of
    /// the distance allowed to a tenth of the part.
    #[test]
    fn a_hole_or_an_island_too_many_is_not_shown() {
        all_refused(&SHAPES, extra_faults);
    }

    /// A loop moved, all of it, by a tenth more than the distance allowed.
    #[test]
    fn a_loop_moved_past_the_distance_allowed_is_not_shown() {
        all_refused(&SHAPES, moved_faults);
    }

    /// A piece of a loop missing (the shortest, a middling and the longest, straight ones among
    /// them), taken twice, or run there, back and there again.
    #[test]
    fn a_piece_missing_or_run_over_again_is_not_shown() {
        all_refused(&SHAPES, piece_faults);
    }

    /// A region wrong only by its sharpest corner or at its seam: a fin out of it, a tenth more
    /// than the distance allowed tall or a twentieth of the part, or a slit into it, each a
    /// hundredth of the distance allowed wide, just under two of it, and five. A slit thinner
    /// than the distance allowed is only sure to be told from about four of it deep.
    #[test]
    fn a_fin_or_a_slit_is_not_shown() {
        all_refused(&["ring", "two holes", "slid square"], fin_faults);
    }

    /// A slit right through the region, or a bridge right over a hole, too thin to have a point
    /// beside it all along: none wide, half the distance allowed and one and a half of it.
    #[test]
    fn a_slit_right_through_or_a_bridge_over_a_hole_is_not_shown() {
        all_refused(&["ring", "two holes", "slid square"], cut_faults);
    }

    /// A block carried along a line, a tight arc and a line: a point of its lower edge just behind
    /// its front is on that edge until the arc begins, and inside only for some 6e-5 of the motion
    /// after. (A case of a search over random paths; its region was refused.)
    #[test]
    fn a_point_inside_only_just_after_the_path_bends_is_found_inside() {
        use super::super::moves::Framed;
        let (along, bent) = (157.491_969_265_808_08, 163.113_471_306_989_8);
        let end = 389.215_327_207_453_5;
        let points = [
            [0.0, 0.0, 1.0],
            [78.745_984_632_904_04, 0.0, 1.0],
            [along, 0.0, 1.0],
            [160.450_018_121_716_25, 0.0, 0.926_953_282_826_421_6],
            [162.575_331_194_561_04, -2.057_449_240_281_445_5, 1.0],
            [243.800_701_962_176_48, -80.689_195_081_715_75, 1.0],
            [325.026_072_729_791_9, -159.320_940_923_150_06, 1.0],
        ]
        .map(|[x, y, w]| [x, y, 0.0, w]);
        let knots = [0.0, 0.0, 0.0, along, along, bent, bent, end, end, end];
        let f = Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap();
        let (l, r, low, high) = (-0.982_952_8, 108.986_358_4, -63.268_228_6, 17.759_268_6);
        let block = [[l, low], [r, low], [r, high], [l, high]];
        let (loops, _) =
            super::super::planar::region_loops_of(&f, PLANE, &block, 3.9e-5, &|| false).unwrap();
        assert_eq!(loops.len(), 1);
    }

    /// The same faults made of what a key sweeps carried along a line, a quarter arc and a line,
    /// 10 across and 1000 across.
    #[test]
    fn a_wrong_region_of_a_key_carried_along_a_curve_is_not_shown() {
        use super::super::moves::{Framed, Rigid};
        for size in [10.0, 1000.0] {
            let r = 0.6;
            let w = det::sqrt(0.5);
            let points = [
                [0.0, 0.0, 1.0],
                [0.4, 0.0, 1.0],
                [0.8, 0.0, 1.0],
                [0.8 + r, 0.0, w],
                [0.8 + r, r, 1.0],
                [0.8 + r, r + 0.4, 1.0],
                [0.8 + r, r + 0.8, 1.0],
            ]
            .map(|[x, y, w]| [x * size, y * size, 0.0, w]);
            let quarter = 0.25 * TAU * r;
            let (a, b, c) = (0.8, 0.8 + quarter, 1.6 + quarter);
            let knots = [0.0, 0.0, 0.0, a, a, b, b, c, c, c];
            let f = Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap();
            let key = [[-0.5, -0.25], [0.5, -0.25], [0.5, 0.25], [-0.5, 0.25]]
                .map(|p| [p[0] * size, p[1] * size]);
            let far = 2.0 * size;
            let (loops, _) =
                super::super::planar::region_loops_of(&f, PLANE, &key, 1e-7 * far, &|| false)
                    .unwrap();
            let flat = Flat::new(&f, PLANE);
            let grid = f.intervals().unwrap();
            for faults in [
                loop_faults as Faults,
                extra_faults,
                moved_faults,
                piece_faults,
                fin_faults,
                cut_faults,
            ] {
                let passed = let_through(&flat, &key, &grid, (&loops, far), faults);
                assert!(passed.is_empty(), "{size}: {passed:#?}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
