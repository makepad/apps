
    use super::*;

    /// The straight segment from `a` to `z` as a degree 1 curve on `[0, 1]`.
    fn segment(a: [f64; 2], z: [f64; 2]) -> NurbsCurve {
        NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![a[0], a[1], 0.0, 1.0, z[0], z[1], 0.0, 1.0],
        }
    }

    /// The quarter circle of radius `r` about `(cx, cy)` from angle 0 to 90 degrees, as a
    /// rational quadratic.
    fn quarter_arc(cx: f64, cy: f64, r: f64) -> NurbsCurve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        NurbsCurve {
            p: 2,
            n: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw: vec![
                cx + r,
                cy,
                0.0,
                1.0,
                (cx + r) * w,
                (cy + r) * w,
                0.0,
                w,
                cx,
                cy + r,
                0.0,
                1.0,
            ],
        }
    }

    fn holds(a: &LoopArea, v: f64) -> bool {
        a.lo <= v && v <= a.hi
    }

    /// A polynomial piece's cell is its Taylor sum alone: for the cubic Bezier through
    /// (0,0) (1,2) (3,-1) (4,1), `int x y' dt` over `[0, 1]` is exactly 2 (from its power
    /// form), and the cell, and its two halves added, hold 2, each no wider than the general
    /// form's enclosure of the same cell. The rational quarter arc is no polynomial piece
    /// and takes the general form.
    #[test]
    fn a_polynomial_piece_is_its_taylor_sum() {
        let cubic = NurbsCurve {
            p: 3,
            n: 4,
            u: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            pw: vec![
                0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 0.0, 1.0, 3.0, -1.0, 0.0, 1.0, 4.0, 1.0, 0.0, 1.0,
            ],
        };
        assert!(polynomial_derivs_at(&cubic, 3, 0.5).is_some());
        let x0 = Ivl::from(0.0);
        let cell = |a: f64, b: f64| {
            let fast = piece_integral(&cubic, 3, a, b, x0).unwrap();
            let general = taylor_cell(&cubic, 3, a, b, x0).unwrap();
            assert!(
                fast.hi - fast.lo <= general.hi - general.lo,
                "{fast:?} {general:?}"
            );
            fast
        };
        let whole = cell(0.0, 1.0);
        let halves = cell(0.0, 0.5) + cell(0.5, 1.0);
        for e in [whole, halves] {
            assert!(e.lo <= 2.0 && 2.0 <= e.hi, "{e:?}");
        }
        assert!(polynomial_derivs_at(&quarter_arc(0.0, 0.0, 1.0), 2, 0.5).is_none());
    }

    /// The whole circle of radius `r` about the origin as one rational quadratic of `pieces`
    /// Bézier pieces of equal turn (interior knots of multiplicity 2), counter-clockwise
    /// from (r, 0).
    fn circle(r: f64, pieces: usize) -> NurbsCurve {
        let half = std::f64::consts::PI / pieces as f64;
        let (mut pw, mut u) = (Vec::new(), vec![0.0; 3]);
        for i in 0..pieces {
            let a = 2.0 * half * i as f64;
            let (cos, sin) = (crate::math::det::cos, crate::math::det::sin);
            let (w, m) = (cos(half), r / cos(half));
            pw.extend([r * cos(a), r * sin(a), 0.0, 1.0]);
            pw.extend([m * cos(a + half) * w, m * sin(a + half) * w, 0.0, w]);
            u.extend(if i + 1 < pieces {
                [(i + 1) as f64; 2].to_vec()
            } else {
                vec![pieces as f64; 3]
            });
        }
        pw.extend([r, 0.0, 0.0, 1.0]);
        NurbsCurve {
            p: 2,
            n: 2 * pieces + 1,
            u,
            pw,
        }
    }

    /// The control polygons decide a square and a circle of eight Bézier pieces both ways,
    /// and give no sign for the circle in four pieces (each piece's box along its chord, r^2,
    /// against the circle's pi r^2), a curve whose interior knot is simple (its spans are not
    /// Bézier pieces) or a far thin annulus whose pieces' hulls are wider than its area: the
    /// certificate decides those.
    #[test]
    fn control_polygons_decide_where_their_hulls_are_thin() {
        for o in [0.0, 1e6] {
            let c = [[o, o], [o + 4.0, o], [o + 4.0, o + 4.0], [o, o + 4.0]];
            let sides: Vec<NurbsCurve> = (0..4).map(|i| segment(c[i], c[(i + 1) % 4])).collect();
            let ccw: Vec<(&NurbsCurve, bool)> = sides.iter().map(|s| (s, true)).collect();
            assert_eq!(bezier_hull_area_sign(&ccw), Some(true));
            let cw: Vec<(&NurbsCurve, bool)> = sides.iter().rev().map(|s| (s, false)).collect();
            assert_eq!(bezier_hull_area_sign(&cw), Some(false));
        }
        let round = circle(3.0, 8);
        assert_eq!(bezier_hull_area_sign(&[(&round, true)]), Some(true));
        assert_eq!(bezier_hull_area_sign(&[(&round, false)]), Some(false));
        assert_eq!(bezier_hull_area_sign(&[(&circle(3.0, 4), true)]), None);

        let mut smooth = circle(3.0, 4);
        smooth.u = vec![0.0, 0.0, 0.0, 1.0, 1.5, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
        assert_eq!(bezier_hull_area_sign(&[(&smooth, true)]), None);

        let (r, t) = (1e4, 1e-3);
        let (outer, inner) = (quarter_arc(0.0, 0.0, r + t), quarter_arc(0.0, 0.0, r));
        let bottom = segment([r, 0.0], [r + t, 0.0]);
        let left = segment([0.0, r + t], [0.0, r]);
        let thin = [
            (&bottom, true),
            (&outer, true),
            (&left, true),
            (&inner, false),
        ];
        assert_eq!(bezier_hull_area_sign(&thin), None);
    }

    /// Wherever the control polygons decide a loop's sign it is the certified one: loops of
    /// four bulging rational quadratic sides (each side's middle control point pushed out
    /// or in, weights from 0.2 to 5), the bulges growing until the sides cross and the
    /// loop's area nears 0 or changes sign, both ways round.
    #[test]
    fn a_sign_the_control_polygons_decide_is_the_certified_one() {
        let k = Kernel::default();
        let corners = [[0.0, 0.0], [5.0, 0.5], [4.5, 4.0], [-0.5, 3.5]];
        let (mut decided, mut tried) = (0, 0);
        for bulge in [-3.0, -2.0, -1.2, -0.6, -0.1, 0.0, 0.3, 0.9, 1.6, 2.5, 4.0] {
            for w in [0.2, 0.7, 1.0, 2.0, 5.0] {
                let sides: Vec<NurbsCurve> = (0..4)
                    .map(|i| {
                        let (a, z): ([f64; 2], [f64; 2]) = (corners[i], corners[(i + 1) % 4]);
                        // outward is to the right of a counter-clockwise side
                        let m = [
                            0.5 * (a[0] + z[0]) + bulge * (z[1] - a[1]),
                            0.5 * (a[1] + z[1]) - bulge * (z[0] - a[0]),
                        ];
                        NurbsCurve {
                            p: 2,
                            n: 3,
                            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                            pw: vec![
                                a[0],
                                a[1],
                                0.0,
                                1.0,
                                m[0] * w,
                                m[1] * w,
                                0.0,
                                w,
                                z[0],
                                z[1],
                                0.0,
                                1.0,
                            ],
                        }
                    })
                    .collect();
                for forwards in [true, false] {
                    let lp: Vec<(&NurbsCurve, bool)> = if forwards {
                        sides.iter().map(|s| (s, true)).collect()
                    } else {
                        sides.iter().rev().map(|s| (s, false)).collect()
                    };
                    tried += 1;
                    let Some(positive) = bezier_hull_area_sign(&lp) else {
                        continue;
                    };
                    decided += 1;
                    match loop_area_sign(&k, &lp).unwrap() {
                        LoopAreaSign::Positive(_) => assert!(positive, "{bulge} {w}"),
                        LoopAreaSign::Negative(_) => assert!(!positive, "{bulge} {w}"),
                        LoopAreaSign::Undecided(a) => {
                            panic!("decided where the certificate is not: {bulge} {w} {a:?}")
                        }
                    }
                }
            }
        }
        assert!(decided > 0 && decided < tried, "{decided} of {tried}");
    }

    /// A square decides positive counter-clockwise and negative clockwise, its enclosure
    /// holding +-16, the same far from the origin.
    #[test]
    fn a_square_decides_both_ways() {
        let k = Kernel::default();
        for o in [0.0, 1e6] {
            let c = [[o, o], [o + 4.0, o], [o + 4.0, o + 4.0], [o, o + 4.0]];
            let sides: Vec<NurbsCurve> = (0..4).map(|i| segment(c[i], c[(i + 1) % 4])).collect();
            let ccw: Vec<(&NurbsCurve, bool)> = sides.iter().map(|s| (s, true)).collect();
            match loop_area_sign(&k, &ccw).unwrap() {
                LoopAreaSign::Positive(a) => assert!(holds(&a, 16.0), "{a:?}"),
                other => panic!("{other:?}"),
            }
            let cw: Vec<(&NurbsCurve, bool)> = sides.iter().rev().map(|s| (s, false)).collect();
            match loop_area_sign(&k, &cw).unwrap() {
                LoopAreaSign::Negative(a) => assert!(holds(&a, -16.0), "{a:?}"),
                other => panic!("{other:?}"),
            }
        }
    }

    /// The quarter annulus between radii 1e4 and 1e4 + 1e-3 about the origin (area
    /// `pi/4 ((r + t)^2 - r^2)` = 15.708, its box 1e8): positive, its enclosure holding the
    /// closed form; the same loop reversed is negative.
    #[test]
    fn a_far_thin_quarter_annulus_decides_around_its_closed_form() {
        let k = Kernel::default();
        let (r, t) = (1e4, 1e-3);
        let area = std::f64::consts::FRAC_PI_4 * ((r + t) * (r + t) - r * r);
        let outer = quarter_arc(0.0, 0.0, r + t);
        let inner = quarter_arc(0.0, 0.0, r);
        let bottom = segment([r, 0.0], [r + t, 0.0]);
        let left = segment([0.0, r + t], [0.0, r]);
        let ccw = [
            (&bottom, true),
            (&outer, true),
            (&left, true),
            (&inner, false),
        ];
        match loop_area_sign(&k, &ccw).unwrap() {
            LoopAreaSign::Positive(a) => {
                assert!(holds(&a, area), "{a:?} misses {area}");
                assert!(a.cells < 200, "{a:?}");
            }
            other => panic!("{other:?}"),
        }
        let cw = [
            (&inner, true),
            (&left, false),
            (&outer, false),
            (&bottom, false),
        ];
        match loop_area_sign(&k, &cw).unwrap() {
            LoopAreaSign::Negative(a) => assert!(holds(&a, -area), "{a:?} misses {}", -area),
            other => panic!("{other:?}"),
        }
    }

    /// A circle of radius 3 far from the origin, as four quarter arcs and as one curve of
    /// four arcs (double interior knots), decides from its chords and arcs' triangles with no
    /// cell, its enclosure holding `9 pi`, either way round; a polyline square too.
    #[test]
    fn a_circle_of_conic_arcs_decides_with_no_cell() {
        let k = Kernel::default();
        let (cx, cy, r) = (1e3, -2e3, 3.0);
        let area = std::f64::consts::PI * r * r;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        // the quarter arcs from angle 0 round to 360, each turned a quarter from the last
        let corners = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
        let arc = |q: usize| {
            let (ax, ay) = corners[q];
            let (bx, by) = corners[(q + 1) % 4];
            NurbsCurve {
                p: 2,
                n: 3,
                u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                pw: vec![
                    cx + r * ax,
                    cy + r * ay,
                    0.0,
                    1.0,
                    (cx + r * (ax + bx)) * w,
                    (cy + r * (ay + by)) * w,
                    0.0,
                    w,
                    cx + r * bx,
                    cy + r * by,
                    0.0,
                    1.0,
                ],
            }
        };
        let arcs: Vec<NurbsCurve> = (0..4).map(arc).collect();
        let mut pw = Vec::new();
        for (q, a) in arcs.iter().enumerate() {
            pw.extend_from_slice(&a.pw[if q == 0 { 0 } else { 4 }..]);
        }
        let whole = NurbsCurve {
            p: 2,
            n: 9,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0],
            pw,
        };
        let ccw: Vec<(&NurbsCurve, bool)> = arcs.iter().map(|a| (a, true)).collect();
        let cw: Vec<(&NurbsCurve, bool)> = arcs.iter().rev().map(|a| (a, false)).collect();
        for (lp, sign) in [
            (ccw, 1.0),
            (cw, -1.0),
            (vec![(&whole, true)], 1.0),
            (vec![(&whole, false)], -1.0),
        ] {
            match area_sign(&k, &lp, &[]).unwrap() {
                LoopAreaSign::Positive(a) if sign > 0.0 => {
                    assert!(holds(&a, area) && a.cells == 0, "{a:?}");
                }
                LoopAreaSign::Negative(a) if sign < 0.0 => {
                    assert!(holds(&a, -area) && a.cells == 0, "{a:?}");
                }
                other => panic!("{other:?}"),
            }
        }
        // a knot of multiplicity one in an arc chain is left to the cells
        let mut single = whole.clone();
        single.u = vec![0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.5, 3.0, 3.0, 4.0, 4.0, 4.0];
        let x0 = Ivl::from(0.0);
        let zero = Ivl::from(0.0);
        assert!(chords_and_bulges(&[(&single, true)], &|_| (zero, zero), x0).is_none());
    }

    /// Loops of area 0 never decide: a curve and its way back, and a figure of eight of two
    /// equal squares of opposite sense. Their enclosures hold 0.
    #[test]
    fn a_loop_of_zero_area_stays_undecided() {
        let k = Kernel::default();
        let arc = quarter_arc(1e4, 0.0, 3.0);
        match loop_area_sign(&k, &[(&arc, true), (&arc, false)]).unwrap() {
            LoopAreaSign::Undecided(a) => assert!(holds(&a, 0.0), "{a:?}"),
            other => panic!("{other:?}"),
        }
        let c = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [2.0, 2.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ];
        let sides: Vec<NurbsCurve> = (0..8).map(|i| segment(c[i], c[(i + 1) % 8])).collect();
        let eight: Vec<(&NurbsCurve, bool)> = sides.iter().map(|s| (s, true)).collect();
        match loop_area_sign(&k, &eight).unwrap() {
            LoopAreaSign::Undecided(a) => assert!(holds(&a, 0.0), "{a:?}"),
            other => panic!("{other:?}"),
        }
    }

    /// A NaN in a curve decides nothing.
    #[test]
    fn a_nan_point_decides_nothing() {
        let k = Kernel::default();
        let a = segment([0.0, 0.0], [1.0, 0.0]);
        let b = segment([1.0, 0.0], [f64::NAN, 1.0]);
        let c = segment([f64::NAN, 1.0], [0.0, 0.0]);
        let r = loop_area_sign(&k, &[(&a, true), (&b, true), (&c, true)]).unwrap();
        assert!(matches!(r, LoopAreaSign::Undecided(_)), "{r:?}");
    }
    /// A unit square on a strip of period 1 written with its top side at its other copy
    /// (`x` 1 lower) decides as the square, its enclosure holding 1, once the top is
    /// shifted back by one period; written with its left side one period up in `y` and
    /// shifted back, likewise. No shifts give exactly [`loop_area_sign`].
    #[test]
    fn a_lifted_square_decides_as_the_square() {
        let k = Kernel::default();
        let sides = [
            segment([0.0, 0.0], [1.0, 0.0]),
            segment([1.0, 0.0], [1.0, 1.0]),
            segment([0.0, 1.0], [-1.0, 1.0]),
            segment([0.0, 1.0], [0.0, 0.0]),
        ];
        let lp: Vec<(&NurbsCurve, bool)> = sides.iter().map(|c| (c, true)).collect();
        let (o, one) = (Ivl::from(0.0), Ivl::from(1.0));
        let shifts = [(o, o), (o, o), (one, o), (o, o)];
        let LoopAreaSign::Positive(a) = lifted_loop_area_sign(&k, &lp, &shifts).unwrap() else {
            panic!("the lifted square is counter-clockwise");
        };
        assert!(holds(&a, 1.0), "{a:?}");
        // no shifts: the same as loop_area_sign
        assert_eq!(
            lifted_loop_area_sign(&k, &lp, &[]).unwrap(),
            loop_area_sign(&k, &lp).unwrap()
        );
        // the square with its left side written one period up in y
        let top = segment([1.0, 1.0], [0.0, 1.0]);
        let left_up = segment([0.0, 2.0], [0.0, 1.0]);
        let lp: Vec<(&NurbsCurve, bool)> = [&sides[0], &sides[1], &top, &left_up]
            .into_iter()
            .map(|c| (c, true))
            .collect();
        let shifts = [(o, o), (o, o), (o, o), (o, Ivl::new(-1.0, -1.0))];
        let LoopAreaSign::Positive(a) = lifted_loop_area_sign(&k, &lp, &shifts).unwrap() else {
            panic!("the square shifted in y is counter-clockwise");
        };
        assert!(holds(&a, 1.0), "{a:?}");
    }

    /// The lifted form never meets the memo: a unit square written with its right side two
    /// periods left (`x` 2 lower) is, unshifted, the clockwise loop (0,0) (1,0) (-1,0)
    /// (-1,1) (1,1) (0,1) of area -1, and shifted back by 2 the square of area 1. With the
    /// memo on, either call first, each gives its own answer and the lifted one keeps nothing.
    #[test]
    fn a_lifted_loop_is_not_answered_from_the_memo() {
        let sides = [
            segment([0.0, 0.0], [1.0, 0.0]),
            segment([-1.0, 0.0], [-1.0, 1.0]),
            segment([1.0, 1.0], [0.0, 1.0]),
            segment([0.0, 1.0], [0.0, 0.0]),
        ];
        let lp: Vec<(&NurbsCurve, bool)> = sides.iter().map(|c| (c, true)).collect();
        let o = Ivl::from(0.0);
        let shifts = [(o, o), (Ivl::from(2.0), o), (o, o), (o, o)];
        for unshifted_first in [true, false] {
            let k = Kernel {
                memoize_curve_caches: true,
                ..Kernel::default()
            };
            let (plain, lifted) = if unshifted_first {
                let plain = loop_area_sign(&k, &lp).unwrap();
                (plain, lifted_loop_area_sign(&k, &lp, &shifts).unwrap())
            } else {
                let lifted = lifted_loop_area_sign(&k, &lp, &shifts).unwrap();
                (loop_area_sign(&k, &lp).unwrap(), lifted)
            };
            let LoopAreaSign::Negative(a) = plain else {
                panic!("unshifted, the loop is clockwise: {plain:?}");
            };
            assert!(holds(&a, -1.0), "{a:?}");
            let LoopAreaSign::Positive(a) = lifted else {
                panic!("lifted, the loop is the square: {lifted:?}");
            };
            assert!(holds(&a, 1.0), "{a:?}");
            assert_eq!(
                k.loop_area_memo.borrow().len(),
                1,
                "only the unshifted loop is kept"
            );
            assert_eq!(loop_area_sign(&k, &lp).unwrap(), plain);
        }
    }

    /// The kernel's memo answers a loop it certified before with the certificate itself, to
    /// the bit (the enclosure and its cell count too): a positive, a negative and an
    /// undecided loop, each certified with the memo off, then twice with it on. A loop and
    /// its reverse are two entries; with the memo off nothing is kept.
    #[test]
    fn a_remembered_loop_area_is_the_certificate() {
        let (r, t) = (1e4, 1e-3);
        let outer = quarter_arc(0.0, 0.0, r + t);
        let inner = quarter_arc(0.0, 0.0, r);
        let bottom = segment([r, 0.0], [r + t, 0.0]);
        let left = segment([0.0, r + t], [0.0, r]);
        let arc = quarter_arc(1e4, 0.0, 3.0);
        let loops: [Vec<(&NurbsCurve, bool)>; 3] = [
            vec![
                (&bottom, true),
                (&outer, true),
                (&left, true),
                (&inner, false),
            ],
            vec![
                (&inner, true),
                (&left, false),
                (&outer, false),
                (&bottom, false),
            ],
            vec![(&arc, true), (&arc, false)],
        ];
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let on = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        for (i, lp) in loops.iter().enumerate() {
            let fresh = format!("{:?}", loop_area_sign(&off, lp).unwrap());
            let first = format!("{:?}", loop_area_sign(&on, lp).unwrap());
            assert_eq!(on.loop_area_memo.borrow().len(), i + 1);
            let again = format!("{:?}", loop_area_sign(&on, lp).unwrap());
            assert_eq!(
                on.loop_area_memo.borrow().len(),
                i + 1,
                "a hit adds nothing"
            );
            assert_eq!(first, fresh);
            assert_eq!(again, fresh);
        }
        assert!(off.loop_area_memo.borrow().is_empty());
        assert!(matches!(
            loop_area_sign(&on, &loops[2]).unwrap(),
            LoopAreaSign::Undecided(_)
        ));
    }

    /// A kernel sharing another's memos (`Kernel::share_memos`) answers a loop the other
    /// certified with the other's certificate, to the bit, and adds no entry; a kernel of its
    /// own keeps nothing of it.
    #[test]
    fn a_loop_area_another_kernel_certified_is_the_certificate() {
        let (r, t) = (1e4, 1e-3);
        let outer = quarter_arc(0.0, 0.0, r + t);
        let inner = quarter_arc(0.0, 0.0, r);
        let bottom = segment([r, 0.0], [r + t, 0.0]);
        let left = segment([0.0, r + t], [0.0, r]);
        let lp = vec![
            (&bottom, true),
            (&outer, true),
            (&left, true),
            (&inner, false),
        ];
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let first = Kernel::default();
        let mut second = Kernel::default();
        second.share_memos(&first.shared_memos());
        let fresh = format!("{:?}", loop_area_sign(&off, &lp).unwrap());
        assert_eq!(format!("{:?}", loop_area_sign(&first, &lp).unwrap()), fresh);
        assert_eq!(
            second.loop_area_memo.borrow().len(),
            1,
            "the first kernel's entry"
        );
        assert_eq!(
            format!("{:?}", loop_area_sign(&second, &lp).unwrap()),
            fresh
        );
        assert_eq!(first.loop_area_memo.borrow().len(), 1, "a hit adds nothing");
        assert!(Kernel::default().loop_area_memo.borrow().is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
