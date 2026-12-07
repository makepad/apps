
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
