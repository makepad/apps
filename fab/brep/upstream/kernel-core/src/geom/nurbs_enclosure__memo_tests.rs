
    use super::*;

    /// A bicubic rational patch over [0, 2] x [0, 1] with interior knots, its points and
    /// weights spread so that no table entry is trivial.
    fn net() -> Nurbs {
        let (p, q, nu, nv) = (3, 3, 5, 4);
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.7, 2.0, 2.0, 2.0, 2.0];
        let v = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let mut pw = Vec::new();
        for i in 0..nu {
            for j in 0..nv {
                let w = 1.0 + 0.1 * ((i * 7 + j * 3) % 5) as f64;
                let (x, y, z) = (
                    i as f64 * 1.3,
                    j as f64 * 0.9,
                    ((i + 2 * j) % 3) as f64 * 0.4,
                );
                pw.extend([x * w, y * w, z * w, w]);
            }
        }
        Nurbs {
            p,
            q,
            nu,
            nv,
            u,
            v,
            pw,
        }
    }

    /// An enclosure taken through the memo, filled or not, is the one computed afresh, bit
    /// for bit, for every order, box and point the certified pass asks of a net.
    #[test]
    fn the_memo_gives_the_fresh_enclosure_bit_for_bit() {
        let n = net();
        let memo = MiddleMemo::default();
        let boxes = [
            (0.1, 0.6, 0.2, 0.9),
            (0.7, 1.9, 0.0, 1.0),
            (0.3, 0.3, 0.4, 0.4),
            (0.5, 1.2, 0.25, 0.75),
            (1.25, 1.25, 0.5, 0.5),
        ];
        let about = [0.7, -0.2, 0.1];
        for _ in 0..2 {
            for &(ua, ub, va, vb) in &boxes {
                for (lk, cont) in [(0, 0), (1, 0), (2, 1)] {
                    let fresh = nurbs_partials_over_box_about(&n, ua, ub, va, vb, lk, cont, about);
                    let held = nurbs_partials_over_box_about_memo(
                        &n, ua, ub, va, vb, lk, cont, about, &memo,
                    );
                    match (fresh, held) {
                        (Ok(f), Ok(h)) => {
                            for a in 0..=lk {
                                for b in 0..=(lk - a) {
                                    let (x, y) = (f.at(a, b), h.at(a, b));
                                    for (s, t) in [(x.x, y.x), (x.y, y.y), (x.z, y.z)] {
                                        assert_eq!(s.lo.to_bits(), t.lo.to_bits());
                                        assert_eq!(s.hi.to_bits(), t.hi.to_bits());
                                    }
                                }
                            }
                        }
                        (Err(_), Err(_)) => {}
                        (f, h) => panic!("fresh {:?} against memo {:?}", f.is_ok(), h.is_ok()),
                    }
                }
            }
        }
    }

    #[test]
    fn control_about_stays_narrow_far_from_origin() {
        let mut n = net();
        let shift = [100_000.0, -200_000.0, 50_000.0];
        for c in n.pw.chunks_exact_mut(4) {
            let w = c[3];
            c[0] += shift[0] * w;
            c[1] += shift[1] * w;
            c[2] += shift[2] * w;
        }
        let (u, v) = (0.37, 0.61);
        let ku = span(&n.u, n.p, n.nu, u);
        let kv = span(&n.v, n.q, n.nv, v);
        let unshifted = partials_over_piece(&n, ku, kv, u, u, v, v, 0, None, Shift::None).unwrap();
        let pt = unshifted.at(0, 0);
        let about = [pt.x.mid(), pt.y.mid(), pt.z.mid()];
        let post =
            partials_over_piece(&n, ku, kv, u, u, v, v, 0, None, Shift::About(about)).unwrap();
        let pre = partials_over_piece(&n, ku, kv, u, u, v, v, 0, None, Shift::ControlAbout(about))
            .unwrap();
        let pre_p = pre.at(0, 0);
        let post_p = post.at(0, 0);
        let pre_w = (pre_p.x.hi - pre_p.x.lo)
            .max(pre_p.y.hi - pre_p.y.lo)
            .max(pre_p.z.hi - pre_p.z.lo);
        let post_w = (post_p.x.hi - post_p.x.lo)
            .max(post_p.y.hi - post_p.y.lo)
            .max(post_p.z.hi - post_p.z.lo);
        assert!(
            pre_w < 1e-10 && pre_w < post_w * 0.05,
            "ControlAbout width {pre_w:e} should be much narrower than post-shift {post_w:e}"
        );
        for (a, b) in [
            (pre_p.x, post_p.x),
            (pre_p.y, post_p.y),
            (pre_p.z, post_p.z),
        ] {
            assert!(
                a.lo <= b.hi && b.lo <= a.hi,
                "intervals must overlap: {a:?} vs {b:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
