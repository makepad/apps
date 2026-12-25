
    use super::*;
    use crate::math::det;
    use crate::nurbs::math::NOW;

    /// Bicubic-by-quadratic surface over a 5 x 4 net with interior knots.
    fn sample() -> Surface {
        let net: Net = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        CPoint::new(x, y, det::sin(x * 0.7 - y * 0.3), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        Surface::new(net, 3, 2, u, v).unwrap()
    }

    #[test]
    fn insert_knot_grows_net_and_keeps_ends() {
        let s = sample();
        let out = insert_knot(&s, 0.7, 2, Direction::U).unwrap();
        assert_eq!(out.n(), 6);
        assert_eq!(out.r(), 10);
        assert_eq!(
            out.u_knots(),
            &[0.0, 0.0, 0.0, 0.0, 0.4, 0.7, 0.7, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(out.cpt(0, 0).unwrap(), s.cpt(0, 0).unwrap());
        assert_eq!(out.cpt(6, 3).unwrap(), s.cpt(4, 3).unwrap());
        let v = insert_knot(&s, 0.25, 1, Direction::V).unwrap();
        assert_eq!(v.m(), 4);
        assert_eq!(v.v_knots(), &[0.0, 0.0, 0.0, 0.25, 0.5, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn insert_knot_errors() {
        let s = sample();
        let par = |r: Result<Surface>| {
            matches!(
                r,
                Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
            )
        };
        assert!(par(insert_knot(&s, 0.0, 1, Direction::U)));
        assert!(par(insert_knot(&s, 1.5, 1, Direction::U)));
        assert!(par(insert_knot(&s, 0.4, 3, Direction::U)));
        assert!(matches!(
            insert_knot(&s, 0.5, 1, Direction::UV),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::CallFailed))
        ));
    }

    #[test]
    fn split_halves_meet() {
        let s = sample();
        let (l, r) = split(&s, 0.6, Direction::U).unwrap();
        assert_eq!(*l.u_knots().last().unwrap(), 0.6);
        assert_eq!(r.u_knots()[0], 0.6);
        for j in 0..=s.m() {
            let a = l.cpt(l.n(), j).unwrap();
            let b = r.cpt(0, j).unwrap();
            assert!((a.x - b.x).abs() < 1e-12 && (a.z - b.z).abs() < 1e-12);
        }
        let (l, r) = split(&s, 0.5, Direction::V).unwrap();
        // 0.5 is a simple knot: one fewer shared row than at a new parameter.
        assert_eq!(l.m() + r.m(), s.m() + s.q() - 1);
    }

    #[test]
    fn decompose_counts_spans() {
        let s = sample();
        let pts = decompose_to_bez(&s).unwrap();
        assert_eq!(pts.len(), 2);
        assert!(pts.iter().all(|row| row.len() == 2));
        let b = &pts[1][1];
        assert_eq!(b.u_knots(), &[0.4, 0.4, 0.4, 0.4, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(b.v_knots(), &[0.5, 0.5, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(b.cpt(3, 2).unwrap(), s.cpt(4, 3).unwrap());
    }

    #[test]
    fn decomposition_can_stop_before_allocating_all_patches() {
        let blank = Patch {
            net: zeros2(1, 1, "test patch").unwrap(),
            u: vec![0.0, 0.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
        };
        let token = crate::kernel::CancelToken::after_polls(3);
        let result = allocate_patches(2, 2, &blank, || token.check("test decomposition"));
        assert!(matches!(result, Err(error) if error.is_cancelled()));
        assert_eq!(token.polls(), Some(3));
    }

    #[test]
    fn iso_curve_boundary_and_interior() {
        let s = sample();
        let c = extract_iso_crv(&s, 0.0, Direction::U).unwrap();
        assert_eq!(c.n(), s.n());
        assert_eq!(c.cpts()[2], s.cpt(2, 0).unwrap());
        let c = extract_iso_crv(&s, 0.3, Direction::V).unwrap();
        assert_eq!(c.n(), s.m());
        assert_eq!(c.knots(), s.v_knots());
    }

    #[test]
    fn insert_knots_matches_repeated_insert_knot() {
        let s = sample();
        let a = insert_knots(&s, &[0.7], Direction::U).unwrap();
        let b = insert_knot(&s, 0.7, 1, Direction::U).unwrap();
        assert_eq!(a.u_knots(), b.u_knots());
        for i in 0..=a.n() {
            for j in 0..=a.m() {
                let (x, y) = (a.cpt(i, j).unwrap(), b.cpt(i, j).unwrap());
                assert!((x.x - y.x).abs() < 1e-12 && (x.z - y.z).abs() < 1e-12);
            }
        }
        assert!(matches!(
            insert_knots(&s, &[], Direction::U),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn extract_patch_whole_and_part() {
        let s = sample();
        let whole = extract_patch(&s, Rectangle::new(0.0, 1.0, 0.0, 1.0)).unwrap();
        assert_eq!(whole.u_knots(), s.u_knots());
        assert_eq!(whole.v_knots(), s.v_knots());
        let part = extract_patch(&s, Rectangle::new(0.2, 0.8, 0.1, 0.9)).unwrap();
        assert_eq!(part.u_knots()[0], 0.2);
        assert_eq!(*part.v_knots().last().unwrap(), 0.9);
        assert!(matches!(
            extract_patch(&s, Rectangle::new(0.5, 0.5, 0.0, 1.0)),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn absurd_degrees_and_sizes_are_errors() {
        // fuzz (nlib.srf_tool_p1..p4): a degree of i64::MAX overflowed the index
        // arithmetic, and scratch arrays sized from it aborted on allocation.
        let s = sample();
        let huge = i64::MAX as usize;
        let (u, v) = (s.u_knots().to_vec(), s.v_knots().to_vec());
        let bad = Surface::new(s.cpts(), huge, s.q(), u, v).unwrap();
        assert!(insert_knot(&bad, 0.5, 1, Direction::U).is_err());
        assert!(decompose_to_bez(&bad).is_err());
        assert!(insert_knot(&s, 0.5, usize::MAX >> 1, Direction::U).is_err());
        assert!(zeros1::<f64>(isize::MAX - 1, "t").is_err());
        // Byte counts past isize::MAX, so the reservation fails on every target; sizes
        // the OS merely cannot back (2^40 x 2^40) are granted lazily on macOS and the
        // zero fill then commits terabytes.
        assert!(zeros2::<f64>(1 << 61, 0, "t").is_err());
        assert!(zeros2::<f64>(0, 1 << 61, "t").is_err());
        assert!(twice(isize::MAX, "t").is_err());
        assert!(degree(DEGREE_RANGE_MAX + 1, "t").is_err());
    }

    thread_local! {
        /// How many whole nets [`Local::of`] copied on this thread (#28903).
        static NET_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Counts a net [`Local::of`] copied (`copied`) instead of borrowing it.
    pub(super) fn count_net_copy(copied: bool) {
        if copied {
            NET_COPIES.with(|c| c.set(c.get() + 1));
        }
    }

    /// `sur` with `extra_rows` more storage rows and `extra_cols` more points per row
    /// than its net in use (the indices unchanged).
    fn in_storage(sur: &Surface, extra_rows: usize, extra_cols: usize) -> Surface {
        let mut net = sur.cpts();
        for row in &mut net {
            row.extend(std::iter::repeat_n(row[0], extra_cols));
        }
        net.extend(std::iter::repeat_n(net[0].clone(), extra_rows));
        let (u, v) = (sur.u_knots().to_vec(), sur.v_knots().to_vec());
        Surface::with_indices(net, u, v, sur.indices()).unwrap()
    }

    /// A rational surface over a `(n+1) x (m+1)` net from a fixed-seed generator.
    fn random_surface(seed: &mut u64, n: usize, m: usize, p: usize, q: usize) -> Surface {
        let mut next = || {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (*seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let net: Net = (0..=n)
            .map(|_| {
                (0..=m)
                    .map(|_| CPoint::new(next(), next(), next(), 0.5 + 1.5 * next()))
                    .collect()
            })
            .collect();
        let knots = |n: usize, p: usize| {
            let mut k = vec![0.0; p + 1];
            k.extend((1..=n - p).map(|i| i as f64 / (n - p + 1) as f64));
            k.extend(std::iter::repeat_n(1.0, p + 1));
            k
        };
        Surface::new(net, p, q, knots(n, p), knots(m, q)).unwrap()
    }

    /// Indices, net and knots in use, written out to the bit (`{:?}` of an `f64`
    /// round-trips), or the error.
    fn out(r: Result<Surface>) -> String {
        r.map_or_else(
            |e| format!("{e:?}"),
            |s| {
                let (u, v) = (s.u_knots(), s.v_knots());
                format!("{:?} {:?} {u:?} {v:?}", s.indices(), s.cpts())
            },
        )
    }

    /// What every routine that reads its net through [`Local::of`] returns for `s`.
    fn every_caller(s: &Surface) -> Vec<String> {
        use crate::nurbs::srf_tool::{p2, p3};
        let mut o = Vec::new();
        for dir in [Direction::U, Direction::V, Direction::UV] {
            let knot = match dir {
                Direction::U => s.u_knots()[s.p() + 1],
                _ => s.v_knots()[s.q() + 1],
            };
            o.push(out(insert_knot(s, 0.37, 1, dir)));
            o.push(format!(
                "{:?}",
                split(s, 0.37, dir).map(|(a, b)| (out(Ok(a)), out(Ok(b))))
            ));
            o.push(format!("{:?}", extract_iso_crv(s, 0.37, dir)));
            o.push(out(insert_knots(s, &[0.2, 0.37, 0.37], dir)));
            o.push(out(p2::elevate_degree(s, 0, dir)));
            o.push(out(p2::elevate_degree(s, 2, dir)));
            let removal = p2::remove_knot_conditional(s, knot, 1, 1e-3, dir);
            o.push(format!(
                "{:?}",
                removal.map(|k| (out(Ok(k.surface)), k.removed))
            ));
            o.push(out(p3::remove_all_knots(s, 1e-3, dir)));
        }
        let bez = decompose_to_bez(s).map(|rows| {
            let all = rows.into_iter().flatten();
            all.map(|b| out(Ok(b))).collect::<Vec<_>>()
        });
        o.push(format!("{bez:?}"));
        for (ul, ur, vb, vt) in [
            (0.0, 1.0, 0.0, 1.0),
            (0.2, 0.8, 0.1, 0.9),
            (0.5, 0.5, 0.0, 1.0),
        ] {
            o.push(out(extract_patch(s, Rectangle::new(ul, ur, vb, vt))));
        }
        o
    }

    /// #28903: `Local::of` borrows the net in use where the storage holds it exactly
    /// (the old code copied it on every call, ~0.5 s of a 40-turn coil's bounds), and
    /// copies it otherwise. Every routine reading it returns the same bits either way.
    #[test]
    fn local_of_borrows_the_net_and_every_caller_returns_the_same_bits() {
        let mut seed = 28_903;
        let mut surfaces = vec![sample()];
        for (n, m, p, q) in [
            (4, 3, 3, 2),
            (6, 5, 2, 3),
            (7, 2, 3, 1),
            (3, 3, 3, 3),
            (1, 1, 1, 1),
        ] {
            surfaces.push(random_surface(&mut seed, n, m, p, q));
        }
        let mut odd = sample();
        *odd.cpt_mut(2, 1).unwrap() = CPoint::new(f64::INFINITY, -0.0, f64::NAN, NOW);
        surfaces.push(odd);

        let copies = || NET_COPIES.with(std::cell::Cell::get);
        for s in &surfaces {
            // The old net, `s.cpts()`, borrowed: extra rows are cut off; wider rows copy.
            let rows = in_storage(s, 2, 0);
            let wide = in_storage(s, 0, 1);
            for (sur, borrowed) in [(s, true), (&rows, true), (&wide, false)] {
                let pw = Local::of(sur, "t").unwrap().pw;
                assert_eq!(matches!(pw, Cow::Borrowed(_)), borrowed);
                assert_eq!(format!("{:?}", &*pw), format!("{:?}", s.cpts()));
            }

            let before = copies();
            let borrowed = every_caller(s);
            let borrowed_copies = copies() - before;
            let before = copies();
            let copied = every_caller(&wide);
            let copied_copies = copies() - before;
            assert_eq!(borrowed, copied);
            assert_eq!(borrowed_copies, 0);
            assert!(copied_copies >= 20, "{copied_copies}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
