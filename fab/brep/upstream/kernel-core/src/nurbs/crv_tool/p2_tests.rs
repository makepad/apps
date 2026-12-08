
    use super::*;
    use crate::nurbs::math::NOW;

    fn pt(x: f64, y: f64, z: f64) -> CPoint {
        CPoint::new(x, y, z, NOW)
    }

    /// A polyline of degree 1 through `xs` (on the x axis) with knots `u`.
    fn polyline(xs: &[f64], u: Vec<f64>) -> Curve {
        Curve::new(xs.iter().map(|&x| pt(x, 0.0, 0.0)).collect(), 1, u).unwrap()
    }

    /// The maps of a set made compatible: identities on entry, as the skin starts them.
    fn mapped(curves: &mut [Curve], tol: f64) -> Vec<Option<KnotMap>> {
        let mut maps: Vec<Option<KnotMap>> = curves
            .iter()
            .map(|c| Some(KnotMap::identity(c.knots())))
            .collect();
        make_compatible_knot_tol_mapped(curves, tol, Some(&mut maps)).unwrap();
        maps
    }

    /// The reparametrisation's map: knots on [0, 2] go to [0, 1] as the curve's own knot
    /// vector says, and every mapped value is a knot of the compatible vector.
    #[test]
    fn the_map_follows_the_reparametrisation() {
        let mut cs = [
            polyline(&[0.0, 1.0, 2.0], vec![0.0, 0.0, 0.5, 1.0, 1.0]),
            polyline(&[0.0, 1.0, 2.0], vec![0.0, 0.0, 1.0, 2.0, 2.0]),
        ];
        let maps = mapped(&mut cs, 0.0);
        let b = maps[1].as_ref().unwrap();
        assert_eq!(b.get(0.0), Some(0.0));
        assert_eq!(b.get(1.0), Some(0.5));
        assert_eq!(b.get(2.0), Some(1.0));
        for (m, c) in maps.iter().zip(&cs) {
            for &(_, v) in &m.as_ref().unwrap().0 {
                assert!(c.knots().iter().any(|k| k.to_bits() == v.to_bits()), "{v}");
            }
        }
    }

    /// The merge's map: knots within the tolerance go to one value, the one the curves'
    /// compatible vector holds; a knot the merge does not touch maps to itself.
    #[test]
    fn the_map_follows_the_merge() {
        let mut cs = [
            polyline(&[0.0, 1.0, 2.0], vec![0.0, 0.0, 0.5, 1.0, 1.0]),
            polyline(&[0.0, 1.0, 3.0, 4.0], vec![0.0, 0.0, 0.5005, 0.8, 1.0, 1.0]),
        ];
        let maps = mapped(&mut cs, 0.01);
        let (a, b) = (maps[0].as_ref().unwrap(), maps[1].as_ref().unwrap());
        let merged = a.get(0.5).unwrap();
        assert_eq!(b.get(0.5005).map(f64::to_bits), Some(merged.to_bits()));
        assert_eq!(b.get(0.8), Some(0.8));
        assert_eq!(cs[0].knots(), cs[1].knots());
    }

    /// A degree elevation keeps the distinct knots: the map is the identity through it.
    #[test]
    fn the_map_is_the_identity_through_a_degree_elevation() {
        let mut cs = [
            polyline(&[0.0, 1.0, 2.0], vec![0.0, 0.0, 0.5, 1.0, 1.0]),
            cubic(),
        ];
        let maps = mapped(&mut cs, 0.0);
        let a = maps[0].as_ref().unwrap();
        assert_eq!(a.get(0.5), Some(0.5));
        assert_eq!(cs[0].degree(), 3);
    }

    /// Cubic with one interior knot at 0.5.
    fn cubic() -> Curve {
        let pw = vec![
            pt(0.0, 0.0, 0.0),
            pt(1.0, 2.0, 0.0),
            pt(2.0, -1.0, 1.0),
            pt(3.0, 3.0, 0.5),
            pt(4.0, 0.0, 2.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        Curve::new(pw, 3, u).unwrap()
    }

    fn close(a: &Curve, b: &Curve, eps: f64) -> bool {
        a.n() == b.n()
            && a.m() == b.m()
            && a.knots()
                .iter()
                .zip(b.knots())
                .all(|(x, y)| (x - y).abs() <= eps)
            && a.cpts().iter().zip(b.cpts()).all(|(x, y)| {
                (x.x - y.x).abs() <= eps && (x.y - y.y).abs() <= eps && (x.z - y.z).abs() <= eps
            })
    }

    #[test]
    fn remove_knots_undoes_refinement() {
        let c = cubic();
        let r = c.refine(&[0.2, 0.3, 0.7]).unwrap();
        let q = r.remove_knots(1e-9).unwrap();
        assert!(close(&q, &c, 1e-9));
        assert_eq!(q.storage(), (q.n() + 1, q.m() + 1));
    }

    #[test]
    fn remove_knots_keeps_needed_knot() {
        let c = cubic();
        let q = c.remove_knots(1e-12).unwrap();
        assert_eq!(q, c);
        let q = c.remove_knots(1e6).unwrap();
        assert_eq!(q.n(), 3);
    }

    #[test]
    fn reduce_degree_once_of_elevated_curve() {
        let c = cubic();
        let e = c.elevate_degree(1).unwrap();
        let red = e.reduce_degree_once(1e-9).unwrap();
        let q = red.curve.unwrap();
        assert_eq!(q.degree(), 3);
        assert!(close(&q, &c, 1e-9));
        assert!(red.max_err < 1e-9);
    }

    #[test]
    fn reduce_degree_once_fails_beyond_tolerance() {
        let red = cubic().reduce_degree_once(1e-12).unwrap();
        assert!(red.curve.is_none());
        assert!(red.max_err > 1e-12);
        let line = Curve::new(
            vec![pt(0.0, 0.0, 0.0), pt(1.0, 1.0, 0.0)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let red = line.reduce_degree_once(1.0).unwrap();
        assert_eq!(
            red,
            DegreeReduction {
                curve: None,
                max_err: 0.0
            }
        );
    }

    #[test]
    fn reduce_degree_repeats() {
        let c = cubic();
        let e = c.elevate_degree(2).unwrap();
        let q = e.reduce_degree(1e-9).unwrap();
        assert_eq!(q.degree(), 3);
        assert!(close(&q, &c, 1e-8));
        assert_eq!(c.reduce_degree(0.0).unwrap(), c);
    }

    #[test]
    fn make_compatible_common_degree_and_knots() {
        let a = cubic();
        let b = Curve::new(
            vec![pt(0.0, 0.0, 0.0), pt(1.0, 1.0, 0.0), pt(2.0, 0.0, 0.0)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let mut v = vec![a, b];
        make_compatible(&mut v).unwrap();
        assert_eq!(v[0].degree(), v[1].degree());
        assert_eq!(v[0].knots(), v[1].knots());
        assert_eq!(v[0].n(), v[1].n());
        assert!(make_compatible(&mut []).is_err());
    }

    #[test]
    fn make_compatible_rescales_different_ranges() {
        let a = cubic();
        let mut b = cubic();
        b.reparam_to_interval(Interval::new(2.0, 5.0)).unwrap();
        let mut v = vec![a, b];
        make_compatible_knot_tol(&mut v, 0.0).unwrap();
        assert_eq!(v[0].param_bounds(), (0.0, 1.0));
        assert_eq!(v[0].knots(), v[1].knots());
    }

    #[test]
    fn adj_knots_removes_short_last_span() {
        let pw = vec![
            pt(0.0, 0.0, 0.0),
            pt(1.0, 2.0, 0.0),
            pt(2.0, -1.0, 1.0),
            pt(3.0, 3.0, 0.5),
            pt(4.0, 0.0, 2.0),
        ];
        let a = Curve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 0.9999, 1.0, 1.0, 1.0, 1.0]).unwrap();
        let mut v = vec![a, cubic()];
        make_compatible_adj_knots(&mut v, 1e-3).unwrap();
        assert_eq!(v[0].knots(), v[1].knots());
        assert!(!v[0].knots().contains(&0.9999));
    }

    #[test]
    fn remove_degen_segs_single_segment_is_noop() {
        let c = Curve::new(
            vec![pt(0.0, 0.0, 0.0), pt(1.0, 1.0, 0.0), pt(2.0, 0.0, 0.0)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        assert_eq!(c.remove_degen_segs(1e-6).unwrap(), None);
    }

    #[test]
    fn remove_degen_segs_none_found() {
        assert_eq!(cubic().remove_degen_segs(1e-9).unwrap(), None);
    }

    /// The removal step on its own: given the segments the search finds it removes as the
    /// whole routine does, it removes only the segments it is given, and it refuses segments
    /// that are not knot-to-knot intervals in order.
    #[test]
    fn remove_segs_removes_the_given_segments_and_refuses_others() {
        // a quadratic with a point span at each end, [0, 1e-4] and [0.9999, 1]
        let c = Curve::new(
            vec![
                pt(0.0, 0.0, 0.0),
                pt(0.0, 0.0, 0.0),
                pt(0.0, 0.0, 0.0),
                pt(1.0, 1.0, 0.0),
                pt(2.0, 0.0, 0.0),
                pt(2.0, 0.0, 0.0),
                pt(2.0, 0.0, 0.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1e-4, 0.5, 0.6, 0.9999, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let tol = 1e-6;
        let found = c.degen_segs(tol).unwrap();
        assert_eq!(found, vec![(0.0, 1e-4), (0.9999, 1.0)]);
        let whole = c.remove_degen_segs(tol).unwrap().unwrap();
        assert_eq!(c.remove_segs(found, tol).unwrap().unwrap(), whole);
        let distinct = |u: &[f64]| {
            let mut d = u.to_vec();
            d.dedup();
            d
        };
        // both point spans go: two interior knots are left
        assert_eq!(distinct(whole.curve.knots()).len(), 4);
        // only the head goes: the tail span stays, still shorter than 2e-4
        let head = c.remove_segs(vec![(0.0, 1e-4)], tol).unwrap().unwrap();
        let knots = distinct(head.curve.knots());
        assert_eq!(knots.len(), 5, "{knots:?}");
        assert!(knots[4] - knots[3] < 2e-4, "{knots:?}");
        for bad in [
            vec![(0.0, 0.0)],
            vec![(1e-4, 0.0)],
            vec![(0.0, 0.25)],
            vec![(f64::NAN, 1e-4)],
            vec![(0.0, f64::INFINITY)],
            vec![(0.9999, 1.0), (0.0, 1e-4)],
            vec![(0.0, 0.5), (1e-4, 1.0)],
        ] {
            let r = c.remove_segs(bad.clone(), tol);
            assert!(
                matches!(r, Err(SolidError::InvalidInput { .. })),
                "{bad:?}: {r:?}"
            );
        }
    }

    /// Fuzz regression: a huge degree overflowed `2 * p` in the knot removal.
    #[test]
    fn huge_degree_is_an_error() {
        let c = cubic();
        for p in [1usize << 31, i64::MAX as usize, usize::MAX] {
            let h = Curve::new(c.cpts().to_vec(), p, c.knots().to_vec()).unwrap();
            let r = h.remove_knots(1e-3);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
            let r = h.reduce_degree_once(1e-3);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
