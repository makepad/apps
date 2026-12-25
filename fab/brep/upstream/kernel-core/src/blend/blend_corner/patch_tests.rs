
    use super::*;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NlSurface;

    /// `S(u, v) = (u + v, v, u^2 / 2)` over the unit square: quadratic in `u`, and its partials
    /// are not orthogonal (`Su . Sv = 1`), so a step that held one parameter and kept the
    /// other's full Newton step would not end at the nearest point.
    fn sheared() -> Surface {
        let rows = [[0.0, 0.0], [0.5, 0.0], [1.0, 0.5]]
            .iter()
            .map(|&[x, z]| {
                vec![
                    CPoint::new(x, 0.0, z, 1.0),
                    CPoint::new(x + 1.0, 1.0, z, 1.0),
                ]
            })
            .collect();
        let net = NlSurface::new(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// `S(u, v) = (u - v, v, 0)` over the unit square: affine, so Newton's full step lands on
    /// the unconstrained foot.
    fn skewed() -> Surface {
        skewed_from(0.0)
    }

    /// [`skewed`] moved `x` along x: `S(u, v) = (x + u - v, v, 0)`.
    fn skewed_from(x: f64) -> Surface {
        let rows = vec![
            vec![
                CPoint::new(x, 0.0, 0.0, 1.0),
                CPoint::new(x - 1.0, 1.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new(x + 1.0, 0.0, 0.0, 1.0),
                CPoint::new(x, 1.0, 0.0, 1.0),
            ],
        ];
        let net = NlSurface::new(
            rows,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// A step the domain cuts short does not end the search. From just inside the corner
    /// `(1, 1)`, the full step to the unconstrained foot `(1.1, 1.2)` of `(-0.1, 1.2, 0)` is cut
    /// back to the corner by a rounding. The nearest point over the domain is on the side
    /// `v = 1`, where the distance falls outward (`Sv . r = u - 0.7 > 0`) and
    /// `|S(u, 1) - p|^2 = (u - 0.9)^2 + 0.04` is least at `u = 0.9`.
    #[test]
    fn a_step_cut_short_by_the_domain_does_not_end_the_search() {
        let k = Kernel::default();
        let guess = Point2::new(1.0 - 1e-13, 1.0 - 1e-13);
        let foot = foot_on_surface(&k, &skewed(), Point3::new(-0.1, 1.2, 0.0), guess)
            .unwrap()
            .unwrap();
        assert!((foot.x - 0.9).abs() < 1e-12 && foot.y == 1.0, "{foot:?}");
    }

    /// An iterate the steps no longer move is the foot (#30357). On `S = (u - v - 1/2, v, 0)`,
    /// at `S(1/2, 0) = 0`, the point `(-d, -d, 0)` with `d = 1e-30` leaves `Su . r = -d` and
    /// `Sv . r = 0`: the distance is level in `v`, so `v` is not held, and the step is
    /// `(-2 d, -d)`, below the rounding of `u = 1/2` and cut at `v = 0`. The same step came back
    /// each time, and the point on the surface had no foot.
    #[test]
    fn an_iterate_the_steps_no_longer_move_is_the_foot() {
        let k = Kernel::default();
        let at = Point2::new(0.5, 0.0);
        let point = Point3::new(-1e-30, -1e-30, 0.0);
        let foot = foot_on_surface(&k, &skewed_from(-0.5), point, at).unwrap();
        assert_eq!(foot, Some(at));
    }

    /// `S(u, v) = (u + v - 5, v, 0)` over `[0, 8] x [0, 1]`: affine, its partials not
    /// orthogonal (`Su . Sv = 1`), and `u` large beside the point's coordinates, as a
    /// round's length parameter is beside a corner's point.
    fn slanted() -> Surface {
        let rows = vec![
            vec![
                CPoint::new(-5.0, 0.0, 0.0, 1.0),
                CPoint::new(-4.0, 1.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new(3.0, 0.0, 0.0, 1.0),
                CPoint::new(4.0, 1.0, 0.0, 1.0),
            ],
        ];
        let net = NlSurface::new(
            rows,
            1,
            1,
            vec![0.0, 0.0, 8.0, 8.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// A point on a side of the domain, off the surface by a rounding, has its foot there,
    /// although every full step leaves the domain by a rounding. `(1/4 + e, -e, 0)` with
    /// `e = 2^-54` (an ulp of 1/4, `EPSILON / 4`) is `S(21/4, 0) + e (1, -1, 0)`: `Sv . r = 0` and
    /// `Su . r = e`, so the full step is `(2e, -e)`. `2e` is under half an ulp of 21/4, so
    /// `u` stays, and the clamp cuts the `-e` back to the side at every iterate: the step
    /// never changes, and a search that ended only on an uncut step never ended (#27669: two
    /// rounds' rails crossing on their sides at a corner had no foot there).
    #[test]
    fn a_point_on_a_side_has_its_foot_though_each_step_leaves_by_a_rounding() {
        let k = Kernel::default();
        let e = f64::EPSILON / 4.0;
        let point = Point3::new(0.25 + e, -e, 0.0);
        let foot = foot_on_surface(&k, &slanted(), point, Point2::new(5.25, 0.0))
            .unwrap()
            .unwrap();
        assert_eq!(foot, Point2::new(5.25, 0.0));
    }

    /// A point a rounding past the domain's corner (a section's end on a round, #29960) has
    /// the corner for its foot: the evaluation clamps there, so the step past it never
    /// came down to rounding. A point past a side has the nearest point along that side: at
    /// `S(1/2, 1)` the distance to `(3/2, 3/2, 1/8)` falls only outward in `v`, and along the
    /// side `|S(u, 1) - p|^2 = (u - 1/2)^2 + 1/4 + (u^2/2 - 1/8)^2` is least at `u = 1/2`.
    #[test]
    fn a_foot_past_the_domain_is_the_nearest_point_over_it() {
        let k = Kernel::default();
        let surface = sheared();
        let corner = Point3::new(2.0 + 1e-10, 1.0 + 1e-10, 0.5);
        let foot = foot_on_surface(&k, &surface, corner, Point2::new(0.5, 0.5))
            .unwrap()
            .unwrap();
        assert_eq!(foot, Point2::new(1.0, 1.0));
        let past = Point3::new(1.5, 1.5, 0.125);
        let foot = foot_on_surface(&k, &surface, past, Point2::new(0.5, 0.5))
            .unwrap()
            .unwrap();
        assert!((foot.x - 0.5).abs() < 1e-12 && foot.y == 1.0, "{foot:?}");
    }

    /// #33211: on a small rational cylinder far from the origin (`(100000, -200000, 50000)`,
    /// `r = 0.051`), 3D evaluation rounding noise (`~3e-11 mm`) produces an irreducible
    /// parameter step `~4e-10` above `4 * EFF_ZERO`. `foot_on_surface` must still converge
    /// cleanly to the exact foot within the 3D rounding floor rather than oscillating for 40
    /// iterations and returning `None`.
    #[test]
    fn a_small_surface_far_from_the_origin_converges_at_its_3d_rounding_floor() {
        let k = Kernel::default();
        let o = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let r = 0.051;
        let len = 0.5;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let arc = [(r, 0.0, 1.0), (r, r, w), (0.0, r, 1.0)];
        let rows: Vec<Vec<CPoint>> = [0.0, len]
            .into_iter()
            .map(|dx| {
                arc.iter()
                    .map(|&(dy, dz, wt)| {
                        CPoint::new((o.x + dx) * wt, (o.y + dy) * wt, (o.z + dz) * wt, wt)
                    })
                    .collect()
            })
            .collect();
        let net = NlSurface::new(
            rows,
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(net, false));
        for &(u, v) in &[(0.125, 0.25), (0.5, 0.5), (0.875, 0.75)] {
            let exact = surface.evaluate_point(&k, Point2::new(u, v)).unwrap();
            let guess = Point2::new(u + 1e-3, v - 1e-3);
            let foot = foot_on_surface(&k, &surface, exact, guess)
                .unwrap()
                .unwrap_or_else(|| panic!("no foot at ({u}, {v})"));
            let got = surface.evaluate_point(&k, foot).unwrap();
            assert!(
                (got - exact).length() < 1e-9,
                "at ({u}, {v}): got {foot:?}, 3D err {}",
                (got - exact).length()
            );
        }
    }

    /// A query near a translated cylinder's axis (`d = 1e-9` from the axis, far off the
    /// surface at `|r| = r = 0.051`) has Gauss-Newton steps smaller than the 3D rounding
    /// floor even far from the true foot. `foot_on_surface` must never return the stalled
    /// off-foot iterate: it must either reach the nearest point or return `None`.
    #[test]
    fn a_query_near_a_cylinders_axis_far_from_the_origin_does_not_stop_early() {
        let k = Kernel::default();
        let o = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let r = 0.051;
        let len = 0.5;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let arc = [(r, 0.0, 1.0), (r, r, w), (0.0, r, 1.0)];
        let rows: Vec<Vec<CPoint>> = [0.0, len]
            .into_iter()
            .map(|dx| {
                arc.iter()
                    .map(|&(dy, dz, wt)| {
                        CPoint::new((o.x + dx) * wt, (o.y + dy) * wt, (o.z + dz) * wt, wt)
                    })
                    .collect()
            })
            .collect();
        let net = NlSurface::new(
            rows,
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(net, false));
        // Query 1e-9 from the axis toward theta = 0 (v = 0); true nearest point is at (0.5, 0.0).
        let query = Point3::new(o.x + 0.5 * len, o.y + 1e-9, o.z);
        let true_foot = surface.evaluate_point(&k, Point2::new(0.5, 0.0)).unwrap();
        // Start roughly 0.6 rad from the true foot along the circular arc.
        let guess = Point2::new(0.5, 0.4);
        if let Some(foot) = foot_on_surface(&k, &surface, query, guess).unwrap() {
            let got = surface.evaluate_point(&k, foot).unwrap();
            assert!(
                (got - true_foot).length() < 1e-6,
                "returned stalled iterate {foot:?}, {} mm from true foot",
                (got - true_foot).length()
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
