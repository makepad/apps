
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::kernel::KernelOptions;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;

    /// The blossom of `x^k` in degree `n` at `i` copies of `hi` and `n - i` of `lo`: the
    /// elementary symmetric sum of degree `k` over its arguments, divided by `C(n, k)`.
    fn blossom(n: u32, k: u32, i: u32, lo: f64, hi: f64) -> f64 {
        let choose = |n: u32, k: u32| -> f64 {
            (0..k).fold(1.0, |c, j| c * f64::from(n - j) / f64::from(j + 1))
        };
        let power = |x: f64, e: u32| (0..e).fold(1.0, |p, _| p * x);
        let sum: f64 = (0..=k.min(i))
            .filter(|&r| k - r <= n - i)
            .map(|r| choose(i, r) * choose(n - i, k - r) * power(hi, r) * power(lo, k - r))
            .sum();
        sum / choose(n, k)
    }

    /// The graph `(u, v, f(u, v))` over `[u0, u1] x [v0, v1]` of the polynomial `f`, given as
    /// (coefficient, power of `u`, power of `v`) terms of degrees at most `pu` and `pv`: one
    /// Bézier patch whose control points are the polynomial's blossoms, so it is the polynomial
    /// exactly.
    fn graph(pu: u32, pv: u32, [u0, u1, v0, v1]: [f64; 4], terms: &[(f64, u32, u32)]) -> Surface {
        let net: Vec<Vec<CPoint>> = (0..=pu)
            .map(|i| {
                (0..=pv)
                    .map(|j| {
                        let x = blossom(pu, 1, i, u0, u1);
                        let y = blossom(pv, 1, j, v0, v1);
                        let z = terms
                            .iter()
                            .map(|&(c, p, q)| {
                                c * blossom(pu, p, i, u0, u1) * blossom(pv, q, j, v0, v1)
                            })
                            .sum();
                        CPoint::new(x, y, z, NOW)
                    })
                    .collect()
            })
            .collect();
        let knots = |lo: f64, hi: f64, p: u32| -> Vec<f64> {
            (0..2 * (p + 1))
                .map(|i| if i <= p { lo } else { hi })
                .collect()
        };
        let (n, m) = (usize::try_from(pu).unwrap(), usize::try_from(pv).unwrap());
        let (uk, vk) = (knots(u0, u1, pu), knots(v0, v1, pv));
        Surface::from(
            BSplineSurface::from_data(n, m, n, m, 2 * n + 1, 2 * m + 1, &net, &uk, &vk).unwrap(),
        )
    }

    /// The surface `(u, v, 1e8 (v - u^2) (v - u^2 - 5e-5))` over `[-0.02, 0.02] x
    /// [-2e-4, 4e-4]`. The plane `z = 0` crosses it on two branches, `v = u^2` and
    /// `v = u^2 + 5e-5`.
    fn two_parabolas() -> Surface {
        let (a, d) = (1.0e8, 5.0e-5);
        // f = a (v^2 - 2 u^2 v + u^4 - d v + d u^2)
        graph(
            4,
            2,
            [-0.02, 0.02, -2.0e-4, 4.0e-4],
            &[
                (a, 0, 2),
                (-2.0 * a, 2, 1),
                (a, 4, 0),
                (-a * d, 0, 1),
                (a * d, 2, 0),
            ],
        )
    }

    /// The march's last step turning past a right angle: on `(u, v, v - 100 u^2)` cut by
    /// `z = 0`, along `v = 100 u^2` from `(-0.3, 9)` down the arm to `(0.02, 0.04)` just past the
    /// vertex, its steps growing on the nearly straight arm until one reaches the end across the
    /// vertex, a turn of about 164 degrees under `ang_tol` 1.2. The curve's end tangent points the
    /// way it runs there, up the other arm (+u, +v), not back down the first one.
    #[test]
    fn a_crossing_whose_last_step_turns_past_a_right_angle_ends_on_its_way() {
        let k = Kernel::new(&KernelOptions::default());
        let c = 100.0;
        let surf = graph(2, 1, [-0.4, 0.4, -0.5, 16.0], &[(1.0, 0, 1), (-c, 2, 0)]);
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let floor = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let on = |u: f64| Point3::new(u, c * u * u, 0.0);
        let r =
            surface_plane_curve(&k, &surf, &floor, on(-0.3), on(0.02), None, 1.0e-4, 1.2).unwrap();
        let ivl = r.curve_3d.natural_interval();
        let pv = r.curve_3d.evaluate(&k, ivl.max(), 1, false, true).unwrap();
        let end = pv[1];
        // the way the crossing runs at u = 0.02: (1, 2 c u, 0)
        let way = Vec3::new(1.0, 2.0 * c * 0.02, 0.0);
        assert!(end.dot(way) > 0.0, "{end:?}");
        assert!(end.angle_between(way).unwrap() < 0.1, "{end:?}");
    }

    /// SolidCraft #26813: an end a rounding error past a parameter value where the surface's
    /// parameter speed jumps. The sheet `z = 0` over `[0, 3] x [0, 1]` has `x = u` up to
    /// `u = 1` and `x = 1 + (u - 1) / 2` past it, `y = v`: one plane, its `u` half as fast
    /// past 1. The plane `x = y` crosses it in the line `u = v` up to `(1, 1, 0)`. Given the
    /// end `(1 + 1e-11, 1, 0)`, within the tolerance of that point, the end's parameters land
    /// past `u = 1`, where the line's `u` runs twice as fast as the curve arrives with. The
    /// curve's uv is the line `u = v` to its end all the same: no hook into the end.
    #[test]
    fn an_end_just_past_a_jump_in_parameter_speed_takes_the_curve_s_side_of_it() {
        let k = Kernel::new(&KernelOptions::default());
        let net: Vec<Vec<CPoint>> = [0.0, 1.0, 2.0]
            .iter()
            .map(|&x| vec![CPoint::new(x, 0.0, 0.0, NOW), CPoint::new(x, 1.0, 0.0, NOW)])
            .collect();
        let surf = Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                1,
                1,
                4,
                3,
                &net,
                &[0.0, 0.0, 1.0, 3.0, 3.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let half = 0.5_f64.sqrt();
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(half, half, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let r = surface_plane_curve(
            &k,
            &surf,
            &cutter,
            Point3::new(0.2, 0.2, 0.0),
            Point3::new(1.0 + 1.0e-11, 1.0, 0.0),
            None,
            1.0e-4,
            0.1,
        )
        .unwrap();
        let ivl = r.uv_surface.natural_interval();
        let (lo, hi) = (ivl.min(), ivl.max());
        // along the whole curve, and ever nearer its end
        let even = (0..=200).map(|i| lo + (hi - lo) * f64::from(i) / 200.0);
        let near =
            (0..40).flat_map(|j| [0.25, 0.5, 0.75].map(|f| hi - (hi - lo) * f * det::powi(0.5, j)));
        for t in even.chain(near) {
            let uv = r.uv_surface.evaluate_point(&k, t).unwrap();
            assert!((uv.x - uv.y).abs() <= 1.0e-9, "at {t}: {uv:?}");
            assert!(uv.x <= 1.0 + 1.0e-9, "at {t}: {uv:?}");
        }
    }

    /// An end the curve's side of a jump would move further than a thousandth of the
    /// tolerance stays where it was accepted. The sheet of
    /// [`an_end_just_past_a_jump_in_parameter_speed_takes_the_curve_s_side_of_it`] with its
    /// parameters a million further on (the jump at `u = 1e6 + 1`), where the probe's step
    /// is 2e-4, and the end `(1.00001, 1.00001, 0)`, really past the jump by 2e-5 in `u`: the
    /// probe reaches the jump, whose side is 7e-6 from the plane, and the curve ends at the
    /// given point all the same, on the plane.
    #[test]
    fn an_end_really_past_a_jump_in_parameter_speed_stays_where_it_is() {
        let k = Kernel::new(&KernelOptions::default());
        let m = 1.0e6;
        let net: Vec<Vec<CPoint>> = [0.0, 1.0, 2.0]
            .iter()
            .map(|&x| vec![CPoint::new(x, 0.0, 0.0, NOW), CPoint::new(x, 2.0, 0.0, NOW)])
            .collect();
        let surf = Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                1,
                1,
                4,
                3,
                &net,
                &[m, m, m + 1.0, m + 3.0, m + 3.0],
                &[m, m, m + 2.0, m + 2.0],
            )
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let half = 0.5_f64.sqrt();
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(half, half, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let end = Point3::new(1.000_01, 1.000_01, 0.0);
        let r = surface_plane_curve(
            &k,
            &surf,
            &cutter,
            Point3::new(0.2, 0.2, 0.0),
            end,
            None,
            1.0e-6,
            0.1,
        )
        .unwrap();
        let ivl = r.curve_3d.natural_interval();
        let last = r.curve_3d.evaluate_point(&k, ivl.max()).unwrap();
        assert!(last.distance(end) <= 1.0e-9, "{last:?}");
        assert!((last.x - last.y).abs() <= 1.0e-9, "{last:?}");
    }

    /// A smooth surface's ends stay where they are accepted, however far from zero its
    /// parameters are. The sheet `(u - 1e6, v, (u - 1e6)^2)` over `u` in `[1e6, 1e6 + 1]`,
    /// cut by `y = 0` from `(0, 0, 0)` to `(1, 0, 1)`: the probe's step is 1e-4 there, over
    /// which the sheet's `u` derivative turns by 2e-4, more than the 1e-4 a jump is read
    /// from. The curve starts and ends at the given points.
    #[test]
    fn a_smooth_surface_s_ends_stay_where_they_are_far_from_the_parameters_zero() {
        let k = Kernel::new(&KernelOptions::default());
        let m = 1.0e6;
        let net: Vec<Vec<CPoint>> = [(0.0, 0.0), (0.5, 0.0), (1.0, 1.0)]
            .iter()
            .map(|&(x, z)| vec![CPoint::new(x, -1.0, z, NOW), CPoint::new(x, 1.0, z, NOW)])
            .collect();
        let surf = Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                2,
                1,
                5,
                3,
                &net,
                &[m, m, m, m + 1.0, m + 1.0, m + 1.0],
                &[-1.0, -1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let (start, end) = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 1.0));
        let r = surface_plane_curve(&k, &surf, &cutter, start, end, None, 1.0e-6, 0.1).unwrap();
        let ivl = r.curve_3d.natural_interval();
        let first = r.curve_3d.evaluate_point(&k, ivl.min()).unwrap();
        let last = r.curve_3d.evaluate_point(&k, ivl.max()).unwrap();
        assert!(first.distance(start) <= 1.0e-9, "{first:?}");
        assert!(last.distance(end) <= 1.0e-9, "{last:?}");
    }

    /// An end's side is the one the curve arrives from, not the one its chord points to. The
    /// sheet `z = x - 1 + y - y^2` over `u` in `[0, 3]`, `v = y` in `[-0.5, 1.5]`, with
    /// `x = u` up to `u = 1` and `x = 1 + (u - 1) / 2` past it, cut by `z = 0`: the curve
    /// `x = 1 - y + y^2`, from `(1.24, 1.2, 0)`, past the jump, back across it at `y = 1` and
    /// on, with `x < 1`, to `(1, 0, 0)` on the jump. Given the end `(1 + 1e-11, 0, 0)` its
    /// parameters land past `u = 1`, the side the chord from the end to the start points to;
    /// the curve arrives from the other, and its uv is `u = 1 - v + v^2` to its end.
    #[test]
    fn an_end_past_a_jump_takes_the_side_the_curve_arrives_from_not_its_chord_s() {
        let k = Kernel::new(&KernelOptions::default());
        // y and y - y^2 over [-0.5, 1.5], as Bezier coefficients
        let across = [(-0.5, -0.75), (0.5, 1.25), (1.5, -0.75)];
        let net: Vec<Vec<CPoint>> = [0.0, 1.0, 2.0]
            .iter()
            .map(|&x| {
                across
                    .iter()
                    .map(|&(y, h)| CPoint::new(x, y, x - 1.0 + h, NOW))
                    .collect()
            })
            .collect();
        let surf = Surface::from(
            BSplineSurface::from_data(
                2,
                2,
                1,
                2,
                4,
                5,
                &net,
                &[0.0, 0.0, 1.0, 3.0, 3.0],
                &[-0.5, -0.5, -0.5, 1.5, 1.5, 1.5],
            )
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let r = surface_plane_curve(
            &k,
            &surf,
            &cutter,
            Point3::new(1.24, 1.2, 0.0),
            Point3::new(1.0 + 1.0e-11, 0.0, 0.0),
            None,
            1.0e-4,
            0.1,
        )
        .unwrap();
        let ivl = r.uv_surface.natural_interval();
        let (lo, hi) = (ivl.min(), ivl.max());
        // ever nearer the end, from a twentieth of the curve before it
        let near = (0..40)
            .flat_map(|j| [0.25, 0.5, 0.75].map(|f| hi - (hi - lo) * 0.05 * f * det::powi(0.5, j)));
        for t in near.chain([hi]) {
            let uv = r.uv_surface.evaluate_point(&k, t).unwrap();
            let on = 1.0 - uv.y + uv.y * uv.y;
            assert!((uv.x - on).abs() <= 1.0e-6, "at {t}: {uv:?}");
            assert!(uv.x <= 1.0 + 1.0e-9, "at {t}: {uv:?}");
        }
        // the uv tangent at the end is the arriving branch's, du = -dv; past the jump it is
        // du = -2 dv
        let rate = r.uv_surface.evaluate(&k, hi, 1, false, true).unwrap()[1];
        assert!((rate.x / rate.y + 1.0).abs() <= 1.0e-6, "{rate:?}");
    }

    /// A span is split on the branch its stations trace. Stations at `u = -0.01` and `0.01` on
    /// `v = u^2` (a turn of 0.04 rad between them) have their chord's middle at `v = 1e-4`,
    /// above the other branch `v = u^2 + 5e-5`: the crossing's point reached from there lies on
    /// that other branch, 5e-5 off the stations' one, in the middle of the chord and nearer
    /// each station than the other is.
    #[test]
    fn a_span_is_split_on_the_branch_its_stations_trace_not_on_one_passing_between_them() {
        let k = Kernel::new(&KernelOptions::default());
        let surf = two_parabolas();
        let tr = Tracer {
            k: &k,
            surf: &surf,
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
            plane_u: Vec3::new(1.0, 0.0, 0.0),
            plane_v: Vec3::new(0.0, 1.0, 0.0),
            g11: 1.0,
            g12: 0.0,
            g22: 1.0,
            det_g: 1.0,
            scale: 1.0,
        };
        let station = |u: f64| {
            let mut uv = Point2::new(u, u * u);
            assert!(tr.onto_plane(&mut uv).unwrap());
            assert!((uv.y - uv.x * uv.x).abs() <= 1.0e-12, "{uv:?}");
            let x = surf.evaluate_point(&k, uv).unwrap();
            let (t, rate) = tr.tangent(uv, Vec3::new(1.0, 0.0, 0.0)).unwrap();
            Station { uv, x, t, rate }
        };
        let (a, b) = (station(-0.01), station(0.01));
        let uv = tr.between(&a, &b, 0.1).unwrap().unwrap();
        // on v = u^2, not on v = u^2 + 5e-5
        assert!((uv.y - uv.x * uv.x).abs() <= 1.0e-9, "{uv:?}");
        assert!(uv.x.abs() <= 0.005, "{uv:?}");
    }

    /// A plane `z = 0` whose `u` runs 100 times faster than its `v`, cut by a plane at 45
    /// degrees along a line nearly along `u`, from a start 2e-6 off the crossing. The crossing's
    /// nearest point is about that far away. The least uv step, which is nearly equal in `u`
    /// and `v` here, lands about 1e-4 along the line instead, past the tolerance (#2907).
    #[test]
    fn an_end_off_the_crossing_goes_to_its_nearest_point_with_uneven_parameter_speeds() {
        let k = Kernel::new(&KernelOptions::default());
        let domain = Extent2d::from_bounds(-1.0, -50.0, 1.0, 50.0);
        let surf = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(100.0, 1.0),
            &domain,
        ));
        // the cutter: y + z + 0.01 x = 0
        let cut = |x: f64, z: f64| Point3::new(x, -z - 0.01 * x, z);
        let along = Vec3::new(1.0, -0.01, 0.0).unitize().unwrap();
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            along,
            along.cross(Vec3::new(0.01, 1.0, 1.0).unitize().unwrap()),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let (start, end) = (cut(10.0, 2.0e-6), cut(20.0, 0.0));
        let c = surface_plane_curve(&k, &surf, &cutter, start, end, None, 4.0e-5, 0.1).unwrap();
        let first = c.curve_3d.evaluate_point(&k, 0.0).unwrap();
        // on the crossing, y = -0.01 x, z = 0, and as near the start as the geometry allows
        assert!(first.z.abs() <= 1.0e-11, "{first:?}");
        assert!((first.y + 0.01 * first.x).abs() <= 1.0e-11, "{first:?}");
        assert!(first.distance(start) <= 3.0e-6, "{}", first.distance(start));
    }

    /// #15767: a curve turning through more than a half turn between its ends. The unit
    /// cylinder about z over 0 to 270 degrees, cut by the plane z = 10 from the arc's start
    /// (1, 0, 10) to its end (0, -1, 10). The chord to the end, (-1, -1, 0), heads against the
    /// arc's start tangent (0, 1, 0), so the heading alone starts the trace out of the domain,
    /// through the 0-degree side. The curve on the surface is the 270-degree arc: every point
    /// lies at distance 1 from the axis on z = 10, and it passes (0, 1, 10) and (-1, 0, 10).
    /// The trace holds the curve to a tenth of `tol` (1e-7) of the exact one, so each sampled
    /// point is within that of the circle; the arc's extreme points are within it too.
    #[test]
    fn a_curve_turning_more_than_a_half_turn_starts_into_the_domain() {
        let k = Kernel::new(&KernelOptions::default());
        let mut cyl = crate::surface::cone::Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            1.0,
            0.0,
            270.0,
            20.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let surf = Surface::from(cyl);
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let (start, end) = (Point3::new(1.0, 0.0, 10.0), Point3::new(0.0, -1.0, 10.0));
        let tol = 1.0e-6;
        let c = surface_plane_curve(&k, &surf, &cutter, start, end, None, tol, 0.1).unwrap();
        let ivl = c.curve_3d.natural_interval();
        let (mut max_y, mut min_x) = (f64::MIN, f64::MAX);
        for i in 0..=400 {
            let p = c
                .curve_3d
                .evaluate_point(
                    &k,
                    ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 400.0,
                )
                .unwrap();
            let radial = (p.x * p.x + p.y * p.y).sqrt();
            assert!((radial - 1.0).abs() <= 0.1 * tol, "{i}: {p:?}");
            assert!((p.z - 10.0).abs() <= 0.1 * tol, "{i}: {p:?}");
            max_y = max_y.max(p.y);
            min_x = min_x.min(p.x);
        }
        // the 401 samples of a 270-degree arc are 0.0118 rad apart: the nearest lies within
        // 1 - cos(0.0059) = 1.8e-5 of an extreme point's coordinate
        assert!(max_y >= 1.0 - 2.0e-5, "{max_y}");
        assert!(min_x <= -1.0 + 2.0e-5, "{min_x}");
    }

    /// A start a little inside an open side of the domain, within `tol` of it, is on that side:
    /// the arc of [`a_curve_turning_more_than_a_half_turn_starts_into_the_domain`] started at
    /// 1e-8 rad (1e-8 mm) past its 0-degree side, as a rail's end lands on the side of a
    /// round's section, within `tol` (1e-6) but far past the domain's own padding. The chord
    /// still heads out through that side; the trace takes the arc into the domain.
    #[test]
    fn a_start_within_tol_of_an_open_side_turning_back_starts_into_the_domain() {
        let k = Kernel::new(&KernelOptions::default());
        let mut cyl = crate::surface::cone::Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            1.0,
            0.0,
            270.0,
            20.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let surf = Surface::from(cyl);
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let inside = 1.0e-8_f64;
        let start = Point3::new(det::cos(inside), det::sin(inside), 10.0);
        let end = Point3::new(0.0, -1.0, 10.0);
        let tol = 1.0e-6;
        let c = surface_plane_curve(&k, &surf, &cutter, start, end, None, tol, 0.1).unwrap();
        let ivl = c.curve_3d.natural_interval();
        let mut max_y = f64::MIN;
        for i in 0..=400 {
            let p = c
                .curve_3d
                .evaluate_point(
                    &k,
                    ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 400.0,
                )
                .unwrap();
            let radial = (p.x * p.x + p.y * p.y).sqrt();
            assert!((radial - 1.0).abs() <= 0.1 * tol, "{i}: {p:?}");
            max_y = max_y.max(p.y);
        }
        assert!(max_y >= 1.0 - 2.0e-5, "{max_y}");
    }

    /// A plane goes on past the face it was made for: an end on the plane `z = 0` but past its
    /// domain (made for a face 2 wide) is on it, by its distance to the plane. Upstream
    /// dropped the end onto the domain, whose edge
    /// lies 2 from it, and answered `false`, so `sm_SurfacePlaneCurve` was never made for a
    /// corner's side curve running past its side face's edge.
    #[test]
    fn an_end_past_a_planes_domain_is_on_the_plane() {
        let k = Kernel::new(&KernelOptions::default());
        let small = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let large = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let floor = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &small,
        ));
        // the wall: x = 0
        let wall = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &large,
        ));
        let ends = [Point3::new(0.0, 0.5, 0.0), Point3::new(0.0, 3.0, 0.0)];
        assert!(ends_on_both(&k, [&floor, &wall], ends, 4.0e-5).unwrap());
        // an end off the plane is still off it
        let off = [ends[0], Point3::new(0.0, 3.0, 1.0e-3)];
        assert!(!ends_on_both(&k, [&floor, &wall], off, 4.0e-5).unwrap());
    }

    /// The curve's uv on a plane whose domain does not hold (0, 0) (tangency-labs/solidcore#3441:
    /// a chamfer's plane over [40, 120] x [0, 42]). The plane `z = 0` is `P(u, v) = (u, v, 0)`
    /// over [40, 120] x [0, 40], cut by the wall `x = 60` from (60, 10, 0) to (60, 30, 0): the
    /// crossing is the line `u = 60` on it, so its uv there runs from (60, 10) to (60, 30), and
    /// every point of it is the curve's point on the plane.
    #[test]
    fn a_crossing_s_uv_on_a_plane_whose_domain_misses_the_origin_is_its_own() {
        let k = Kernel::new(&KernelOptions::default());
        let floor = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(40.0, 0.0, 120.0, 40.0),
        ));
        let wall = Surface::from(Plane::new(
            Point3::new(60.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0),
        ));
        let (start, end) = (Point3::new(60.0, 10.0, 0.0), Point3::new(60.0, 30.0, 0.0));
        let tol = 1.0e-6;
        let c = surface_plane_curve(&k, &wall, &floor, start, end, None, tol, 0.1).unwrap();
        let ivl = c.uv_plane.natural_interval();
        for (t, want) in [(ivl.min(), (60.0, 10.0)), (ivl.max(), (60.0, 30.0))] {
            let uv = c.uv_plane.evaluate_point(&k, t).unwrap();
            assert!((uv.x - want.0).abs() <= 0.1 * tol, "{uv:?}");
            assert!((uv.y - want.1).abs() <= 0.1 * tol, "{uv:?}");
        }
        for i in 0..=10 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 10.0;
            let uv = c.uv_plane.evaluate_point(&k, t).unwrap();
            let on = floor.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
            let p = c.curve_3d.evaluate_point(&k, t).unwrap();
            assert!(on.distance(p) <= 0.1 * tol, "{i}: {on:?} {p:?}");
        }
    }

    /// The same on a curved crossing and a plane with uneven scales: the unit cylinder about
    /// the line x = 100, y = 50 (0 to 270 degrees) cut by the plane z = 10 with
    /// `P(u, v) = (2 u, v / 2, 10)` over [40, 60] x [90, 110], which holds the crossing but not
    /// (0, 0). The curve from (101, 50, 10) to (100, 49, 10) has its uv on the plane at
    /// (50.5, 100) and (50, 98), and the plane at the curve's uv is the curve's point all along
    /// (both are the same stations' cubics, and the plane is affine).
    #[test]
    fn a_curved_crossing_s_uv_on_a_scaled_plane_away_from_the_origin_is_its_own() {
        let k = Kernel::new(&KernelOptions::default());
        let mut cyl = crate::surface::cone::Cone::new_cylinder_bounded(
            Point3::new(100.0, 50.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            1.0,
            0.0,
            270.0,
            20.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let surf = Surface::from(cyl);
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 0.5),
            &Extent2d::from_bounds(40.0, 90.0, 60.0, 110.0),
        ));
        let (start, end) = (
            Point3::new(101.0, 50.0, 10.0),
            Point3::new(100.0, 49.0, 10.0),
        );
        let tol = 1.0e-6;
        let c = surface_plane_curve(&k, &surf, &cutter, start, end, None, tol, 0.1).unwrap();
        let ivl = c.uv_plane.natural_interval();
        for (t, want) in [(ivl.min(), (50.5, 100.0)), (ivl.max(), (50.0, 98.0))] {
            let uv = c.uv_plane.evaluate_point(&k, t).unwrap();
            assert!((uv.x - want.0).abs() <= 0.1 * tol, "{uv:?}");
            assert!((uv.y - want.1).abs() <= 0.1 * tol, "{uv:?}");
        }
        for i in 0..=40 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 40.0;
            let uv = c.uv_plane.evaluate_point(&k, t).unwrap();
            let on = cutter.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
            let p = c.curve_3d.evaluate_point(&k, t).unwrap();
            assert!(on.distance(p) <= 0.1 * tol, "{i}: {on:?} {p:?}");
        }
    }

    /// An end off the plane: a typed blend failure that keeps the bare `Upstream`'s status
    /// (#13790).
    #[test]
    fn an_end_off_the_plane_is_a_typed_failure() {
        let k = Kernel::new(&KernelOptions::default());
        let domain = Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0);
        let plane = |o: Point3, u: Vec3, v: Vec3| {
            Surface::from(Plane::new(o, u, v, Vec2::new(1.0, 1.0), &domain))
        };
        let surf = plane(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        // the cutter: x = 0
        let cutter = plane(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let (start, end) = (Point3::new(5.0, 0.0, 0.0), Point3::new(0.0, 10.0, 0.0));
        let e = surface_plane_curve(&k, &surf, &cutter, start, end, None, 1.0e-6, 0.1).unwrap_err();
        assert!(matches!(
            e.blend_failure(),
            Some(BlendFailure::PlaneCurveEndOff { at_end: false, .. })
        ));
        assert_eq!(e.operation(), OP);
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// When an accepted endpoint lands slightly past an open side of the surface's natural
    /// domain (within `tol`, as `onto_plane_nearest` produces at a shallow concave mitre
    /// between a planar chamfer and a curved chamfer), the march keeps that endpoint inside
    /// its allowed parameter range instead of reversing away from it or failing with
    /// `PlaneCurveLeavesDomain`.
    #[test]
    fn an_endpoint_slightly_past_an_open_boundary_traces_without_leaving_domain() {
        let k = Kernel::new(&KernelOptions::default());
        // Curved patch (u, v, 0.1 u^2) over [0, 1] x [0, 1] with out-of-bounds evaluation
        // enabled, matching a ProceduralBlend's certified net.
        let mut surf = graph(2, 1, [0.0, 1.0, 0.0, 1.0], &[(0.1, 2, 0)]);
        crate::surface::surface::p3::set_out_of_bounds_enabled(&mut surf, true);

        // Cutting plane x + 1e-5 y = 0: crosses the patch along u = -1e-5 v, starting on the
        // open boundary at (0, 0, 0) and ending slightly behind u_min = 0 at (-1e-5, 1, 1e-11),
        // well within tol = 4e-5 of the domain boundary (0, 1, 0).
        let domain = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let pu = Vec3::new(-1.0e-5, 1.0, 0.0).unitize().unwrap();
        let pv = Vec3::new(0.0, 0.0, 1.0);
        let cutter = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            pu,
            pv,
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let start = Point3::new(0.0, 0.0, 0.0);
        let end = Point3::new(-1.0e-5, 1.0, 1.0e-11);
        let tol = 4.0e-5;
        let c = surface_plane_curve(&k, &surf, &cutter, start, end, None, tol, 0.1).unwrap();
        let ivl = c.curve_3d.natural_interval();
        let p0 = c.curve_3d.evaluate_point(&k, ivl.min()).unwrap();
        let p1 = c.curve_3d.evaluate_point(&k, ivl.max()).unwrap();
        assert!(p0.distance(start) <= 1.0e-10, "{p0:?}");
        // `onto_plane_nearest` projects the boundary drop `(0, 1, 0)` orthogonally onto
        // `x + 1e-5 y = 0`, shifting `v` by `-1e-10 / (1 + 1e-10)` (which rounds slightly
        // above `1e-10` in f64 at `y = 1`).
        assert!(p1.distance(end) <= 1.0e-9, "{p1:?}");
        assert!((p1.x + 1.0e-5 * p1.y).abs() <= 1.0e-12, "{p1:?}");
        for i in 0..=20 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 20.0;
            let p = c.curve_3d.evaluate_point(&k, t).unwrap();
            assert!((p.x + 1.0e-5 * p.y).abs() <= 0.1 * tol, "{i}: {p:?}");
            assert!((p.z - 0.1 * p.x * p.x).abs() <= 0.1 * tol, "{i}: {p:?}");
        }
    }

    /// SolidCraft #2797: a rational ruled surface whose rail weights differ 25-fold (`w = 25` at
    /// `v = 0` vs `w = 1` at `v = 1`) has `dv/ds ≈ 25` at `v = 0`, so the march's first linear
    /// UV step (`h = 0.0625 * chord`) predicts `v ≈ 1.57 > 1.0`. Halving `h` keeps the trace
    /// inside `[0, 1]` and produces the exact crossing from `v = 0` to `v = 1`, both with
    /// clamped and out-of-bounds surface evaluation.
    #[test]
    fn a_steep_rational_parametrization_halves_its_step_instead_of_leaving_domain() {
        let k = Kernel::new(&KernelOptions::default());
        // Degree 2 in u, degree 1 in v over [0, 1] x [0, 1]:
        //   v = 0 (w0 = 25): (u, 0, u^2 - 0.25)  -> crosses z = 0 at u = 0.5, P = (0.5, 0, 0)
        //   v = 1 (w1 = 1):  (u, 1, u^2 - 0.36)  -> crosses z = 0 at u = 0.6, P = (0.6, 1, 0)
        let (w0, w1) = (25.0, 1.0);
        let z0 = [
            blossom(2, 2, 0, 0.0, 1.0),
            blossom(2, 2, 1, 0.0, 1.0),
            blossom(2, 2, 2, 0.0, 1.0),
        ];
        let net: Vec<Vec<CPoint>> = (0..=2)
            .map(|i| {
                let u = blossom(2, 1, i, 0.0, 1.0);
                let zu = z0[i as usize];
                vec![
                    CPoint::new(w0 * u, 0.0, w0 * (zu - 0.25), w0),
                    CPoint::new(w1 * u, w1, w1 * (zu - 0.36), w1),
                ]
            })
            .collect();
        let uk = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let vk = [0.0, 0.0, 1.0, 1.0];
        let floor = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        let start = Point3::new(0.5, 0.0, 0.0);
        let end = Point3::new(0.6, 1.0, 0.0);
        let tol = 1.0e-5;

        for out_of_bounds in [false, true] {
            let mut surf =
                Surface::from(BSplineSurface::from_data(2, 1, 2, 1, 5, 3, &net, &uk, &vk).unwrap());
            crate::surface::surface::p3::set_out_of_bounds_enabled(&mut surf, out_of_bounds);
            let c = surface_plane_curve(&k, &surf, &floor, start, end, None, tol, 0.1).unwrap();
            let ivl = c.curve_3d.natural_interval();
            assert!(
                c.curve_3d
                    .evaluate_point(&k, ivl.min())
                    .unwrap()
                    .distance(start)
                    <= 1.0e-10,
                "out_of_bounds={out_of_bounds}"
            );
            assert!(
                c.curve_3d
                    .evaluate_point(&k, ivl.max())
                    .unwrap()
                    .distance(end)
                    <= 1.0e-10,
                "out_of_bounds={out_of_bounds}"
            );
            for i in 0..=40 {
                let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 40.0;
                let p = c.curve_3d.evaluate_point(&k, t).unwrap();
                let uv = c.uv_surface.evaluate_point(&k, t).unwrap();
                assert!(
                    p.z.abs() <= 0.1 * tol,
                    "out_of_bounds={out_of_bounds} {i}: {p:?}"
                );
                assert!(
                    (-1.0e-9..=1.0 + 1.0e-9).contains(&uv.x)
                        && (-1.0e-9..=1.0 + 1.0e-9).contains(&uv.y),
                    "out_of_bounds={out_of_bounds} {i}: uv={uv:?}"
                );
                let on = surf.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                assert!(
                    on.distance(p) <= 0.1 * tol,
                    "out_of_bounds={out_of_bounds} {i}: on={on:?} p={p:?}"
                );
            }
        }
    }

    /// Halving `h` on an out-of-domain predictor step must still report
    /// `BlendFailure::PlaneCurveLeavesDomain` (not `PlaneCurveStepVanished`) when the crossing
    /// genuinely exits an open boundary before reaching the end.
    #[test]
    fn a_crossing_that_leaves_an_open_boundary_still_reports_leaving_domain() {
        let k = Kernel::new(&KernelOptions::default());
        // (u, v, v - 0.5) over [0, 1] x [0, 1], cut by z = 0 along v = 0.5.
        // Starting at (0.5, 0.5, 0) with heading (-1, 0, 0) marches straight through u = 0,
        // away from end = (0.9, 0.5, 0).
        let surf = graph(1, 1, [0.0, 1.0, 0.0, 1.0], &[(1.0, 0, 1), (-0.5, 0, 0)]);
        let floor = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        let err = surface_plane_curve(
            &k,
            &surf,
            &floor,
            Point3::new(0.5, 0.5, 0.0),
            Point3::new(0.9, 0.5, 0.0),
            Some(Vec3::new(-1.0, 0.0, 0.0)),
            1.0e-5,
            0.1,
        )
        .unwrap_err();
        assert!(
            matches!(
                err.blend_failure(),
                Some(BlendFailure::PlaneCurveLeavesDomain { u, .. }) if *u < 0.0
            ),
            "{err:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
