
    use super::*;

    /// The part of the unit sphere with `x < cut` (or past it) as facets: rings about x of 24
    /// facets, from the rim to the pole; and its rim.
    #[allow(clippy::type_complexity)]
    fn cap(cut: f64, low: bool) -> (Vec<[[f64; 3]; 3]>, Vec<[f64; 3]>) {
        let (rings, round) = (12, 24);
        let from = det::acos(cut);
        let to = if low { std::f64::consts::PI } else { 0.0 };
        let at = |i: i32, k: i32| {
            let polar = from + (to - from) * f64::from(i) / f64::from(rings);
            let turn = std::f64::consts::TAU * f64::from(k % round) / f64::from(round);
            let r = det::sin(polar);
            [det::cos(polar), r * det::cos(turn), r * det::sin(turn)]
        };
        let mut facets = Vec::new();
        for i in 0..rings {
            for k in 0..round {
                facets.push([at(i, k), at(i + 1, k), at(i + 1, k + 1)]);
                facets.push([at(i, k), at(i + 1, k + 1), at(i, k + 1)]);
            }
        }
        (facets, (0..=round).map(|k| at(0, k)).collect())
    }

    #[test]
    fn a_large_cap_gets_the_axis_out_through_its_rim() {
        // x < 0.6 holds both poles on z, and the axis goes out at +x; x > -0.6 at -x.
        let none: &[[f64; 3]] = &[];
        for (cut, low, x) in [(0.6, true, 1.0), (-0.6, false, -1.0)] {
            let (facets, rim) = cap(cut, low);
            for prefer in [none, &[[1.0, 0.0, 0.0]]] {
                let d = rim_axis([0.0; 3], 1.0, &facets, &[&rim], prefer, 1e-6).unwrap();
                // Out through the rim, not one exact direction: a ray through a mesh vertex can
                // slip between its facets by rounding, and a facet's own direction is then taken.
                assert!(d[0] * x > 0.9, "{d:?}");
            }
        }
    }

    #[test]
    fn a_small_cap_and_a_rim_round_the_axis_are_left_as_they_are() {
        // x > 0.6 has neither pole on z.
        let (facets, rim) = cap(0.6, false);
        assert!(rim_axis([0.0; 3], 1.0, &facets, &[&rim], &[], 1e-6).is_none());
        // The large cap turned to z < 0.6: the axis z goes through its rim.
        let turned = |p: [f64; 3]| [p[1], p[2], p[0]];
        let (facets, rim) = cap(0.6, true);
        let facets: Vec<_> = facets.into_iter().map(|t| t.map(turned)).collect();
        let rim: Vec<_> = rim.into_iter().map(turned).collect();
        assert!(rim_axis([0.0; 3], 1.0, &facets, &[&rim], &[], 1e-6).is_none());
    }

    /// A flat facet of area 1 on its own plane, one corner moved 0.25 off it, at the tolerance 0.5:
    /// 1 * (0.5 + 0.25). The same on a plane 0.125 below, which is nearer than the corner moved.
    #[test]
    fn a_facets_gap_on_a_surface_takes_the_furthest_corner() {
        let t = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let moved = [[0.0, 0.0, 0.25], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let below = Analytic::Plane {
            origin: [0.0, 0.0, -0.125],
            normal: [0.0, 0.0, 1.0],
        };
        for on in [None, Some(&below)] {
            let gap = facet_gap_on(t, moved, on, 0.5);
            assert!((gap - 0.75).abs() < 1e-12, "{gap}");
        }
    }

    #[test]
    fn a_facets_gap_bounds_the_volume_under_its_sphere() {
        // The octant's facet: the ball's eighth less the corner tetrahedron, 4π/3/8 - 1/6 = 0.3569.
        let t = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let gap = facet_gap(t, t, 0.0);
        assert!(gap > std::f64::consts::PI / 6.0 - 1.0 / 6.0, "{gap}");
        // A quarter of a cylinder of radius 1 and height 100 on one flat side: π/4 - 1/2 = 0.2854 of
        // each unit of height, half of it over either facet, and a bound its length only scales.
        let side = |h: f64| {
            let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
            facet_gap([x, y, [0.0, 1.0, h]], [x, y, y], 0.0) / h
        };
        let half = 0.5 * (0.25 * std::f64::consts::PI - 0.5);
        assert!(
            side(100.0) > half && side(100.0) < 10.0 * half,
            "{}",
            side(100.0)
        );
        assert!((side(100.0) - side(1.0)).abs() < 1e-9);
        // Flat, the surface is only off by what it is off at the corners.
        let up = [[0.0, 0.0, 1.0]; 3];
        let flat = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!((facet_gap(flat, up, 0.25) - 0.25).abs() < 1e-12);
        // However small the facet: legs of 1e-5 have an area of 5e-11.
        let small = [[0.0, 0.0, 0.0], [1e-5, 0.0, 0.0], [0.0, 1e-5, 0.0]];
        assert!((facet_gap(small, up, 0.25) / (5e-11 * 0.25) - 1.0).abs() < 1e-9);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
