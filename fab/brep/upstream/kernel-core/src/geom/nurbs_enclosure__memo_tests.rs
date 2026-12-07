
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
