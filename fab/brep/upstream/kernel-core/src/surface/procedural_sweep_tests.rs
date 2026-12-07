
    use super::*;

    /// The series enclosure holds the library's atan, and is tight.
    #[test]
    fn atan_is_enclosed() {
        for x in [0.0, 1e-9, 0.05, 0.0985, 0.19891, 0.5] {
            let e = atan_point(x);
            let y = det::atan(x);
            assert!(e.lo <= y && y <= e.hi, "{x}: {e:?} misses {y}");
            assert!(e.hi - e.lo <= 1e-13 * y + 1e-290, "{x}: {e:?} is loose");
        }
        assert_eq!(atan_point(0.6), Ivl::whole());
        assert_eq!(atan_point(-0.1), Ivl::whole());
    }

    /// The lift's error enclosed at its extreme: no sampled value exceeds it, and the
    /// densest samples come within a part in a million of it (it is no looser).
    #[test]
    fn the_lift_error_bound_is_its_maximum() {
        for half in [MAX_HALF_ANGLE, 0.1, 1e-3] {
            let tau = det::tan(0.5 * half);
            let k = 2.0 * (1.0 + tau * tau) * det::atan(tau) / tau;
            let e = |x: f64| k * x / (1.0 + x * x) - 2.0 * det::atan(x);
            let bound = lift_error_bound(tau);
            let mut most = 0.0_f64;
            for i in 0..=20_000 {
                let x = tau * f64::from(i) / 20_000.0;
                most = most.max(e(x).abs());
            }
            assert!(most <= bound, "{half}: sampled {most} past {bound}");
            assert!(
                most >= bound * (1.0 - 1e-6),
                "{half}: {bound} loose, {most}"
            );
        }
    }

    /// The offset's error enclosed: past every sampled value, within its stopping margin.
    #[test]
    fn the_offset_error_bound_holds_and_is_tight() {
        for half in [MAX_HALF_ANGLE, 0.05] {
            let tau = det::tan(0.5 * half);
            let bound = offset_error_bound(tau);
            let mut most = 0.0_f64;
            for i in 0..=20_000 {
                let x = Ivl::from(tau * f64::from(i) / 20_000.0);
                most = most.max(offset_error_sq(tau, x).mid().sqrt());
            }
            assert!(most <= bound, "{half}: sampled {most} past {bound}");
            assert!(
                most >= bound * (1.0 - 2.0 * SUP_REL),
                "{half}: {bound} loose, {most}"
            );
        }
    }

    #[test]
    fn hostile_definitions_are_refused() {
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(5.0, 0.0, 1.0),
        )
        .unwrap();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let motion = ScrewMotion::new(Point3::ZERO, z, 1.5, None).unwrap();
        let ok = ProceduralSweep::create(&line, motion.clone(), &[0.0, 0.5, 1.0], &[0.25, 0.25]);
        assert!(ok.is_ok_and(|s| s.bound() > 0.0));
        for (stations, halves) in [
            (vec![0.0], vec![]),
            (vec![0.0, 0.0], vec![0.25]),
            (vec![1.0, 0.0], vec![0.25]),
            (vec![0.0, f64::NAN], vec![0.25]),
            (vec![0.0, 1.0], vec![0.0]),
            (vec![0.0, 1.0], vec![1.0]),
            (vec![0.0, 1.0], vec![f64::NAN]),
            (vec![0.0, 1.0], vec![]),
            (vec![0.0, 1.0], vec![0.25, 0.25]),
            (vec![0.0, 0.5, 1.0], vec![0.25, 0.0]),
        ] {
            assert!(ProceduralSweep::create(&line, motion.clone(), &stations, &halves).is_err());
        }
        assert!(ScrewMotion::new(Point3::ZERO, Vec3::ZERO, 1.0, None).is_err());
        assert!(ScrewMotion::new(Point3::ZERO, z, 0.0, None).is_err());
        assert!(ScrewMotion::new(Point3::ZERO, z, f64::INFINITY, None).is_err());
        assert!(RadialLaw::new(Vec3::X, vec![], vec![]).is_err());
        assert!(RadialLaw::new(Vec3::X, vec![1.0, 0.0], vec![0.0, 0.0]).is_err());
        assert!(RadialLaw::new(Vec3::X, vec![0.0], vec![f64::NAN]).is_err());
        assert!(RadialLaw::new(Vec3::ZERO, vec![0.0], vec![0.0]).is_err());
    }

    /// Spans of different half angles: each turns by its own (the angle at a span's end
    /// is its station), and the bound is the larger half angle's, which a definition of
    /// that half angle alone has.
    #[test]
    fn each_span_keeps_its_own_half_angle() {
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(5.0, 0.0, 1.0),
        )
        .unwrap();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let law = RadialLaw::new(Vec3::X, vec![0.0, 2.0], vec![0.0, 0.5]).unwrap();
        let motion = ScrewMotion::new(Point3::ZERO, z, 1.5, Some(law)).unwrap();
        // a span of 0.2 then two of 0.1: half angles 0.1 and 0.05
        let stations = [0.0, 0.2, 0.3, 0.4];
        let mixed =
            ProceduralSweep::create(&line, motion.clone(), &stations, &[0.1, 0.05, 0.05]).unwrap();
        assert_eq!(mixed.half_angles(), &[0.1, 0.05, 0.05]);
        assert_eq!(mixed.half_angle(), 0.1);
        for (t, want) in [(0.0, 0.0), (0.2, 0.2), (0.3, 0.3), (0.4, 0.4)] {
            assert!((mixed.turn_at(t).0 - want).abs() < 1e-15, "{t}");
        }
        // mid-span, the arc turns as a span of its own half angle does
        for (t0, t1, half) in [(0.0_f64, 0.2_f64, 0.1_f64), (0.2, 0.3, 0.05)] {
            let t = t0 + 0.3 * (t1 - t0);
            let s = 2.0 * (t - t0) / (t1 - t0) - 1.0;
            let want = 0.5 * (t0 + t1) + 2.0 * det::atan(det::tan(0.5 * half) * s);
            assert!((mixed.turn_at(t).0 - want).abs() < 1e-15, "{t}");
        }
        let wide = ProceduralSweep::create(&line, motion.clone(), &[0.0, 0.2], &[0.1]).unwrap();
        let narrow =
            ProceduralSweep::create(&line, motion, &[0.2, 0.3, 0.4], &[0.05, 0.05]).unwrap();
        assert!(narrow.bound() < wide.bound());
        // the floor grows with the stations' largest angle: the wide span alone has the
        // same error terms over smaller angles
        assert!(mixed.bound() >= wide.bound());
        assert!(mixed.bound() <= wide.bound() * (1.0 + 1e-6));
    }

    /// SolidCraft #26077: `create_path_exact` certifies a closed rounded-square path with an
    /// axially offset profile (both near and far from the origin) within `ZONE_TOL_3D`, keeping
    /// the exact 17-control-point net instead of blowing the cell budget and falling back to a
    /// dense fitted skin.
    #[test]
    fn path_exact_certifies_rounded_square_with_axially_offset_profile() {
        use crate::curve::composite_curve::CompositeCurve;
        use crate::curve::curve::Curve;
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::geom::extent1d::Extent1d;
        use crate::geom::tol::ZONE_TOL_3D;
        use crate::kernel::KernelOptions;
        use std::f64::consts::FRAC_PI_2;

        let k = Kernel::new(&KernelOptions::default());
        let r = 4.0_f64;
        let line = |a: [f64; 3], b: [f64; 3]| {
            BSplineCurve::create_line_segment(
                3,
                Point3::new(a[0], a[1], a[2]),
                Point3::new(b[0], b[1], b[2]),
            )
            .unwrap()
        };
        let arc = |c: [f64; 3], x: [f64; 3], y: [f64; 3]| {
            let e = Ellipse::new_circle(
                &k,
                Point3::new(c[0], c[1], c[2]),
                Vec3::new(x[0], x[1], x[2]),
                Vec3::new(y[0], y[1], y[2]),
                Extent1d::from_min_max(0.0, 90.0),
                r,
                &EllipseOptions::default(),
            )
            .unwrap();
            e.base
        };

        // Closed 40x40 rounded square translated so its start sits at (0, 0, 0) with tangent +X,
        // matching `prepare_curve_sweep` in `curve_sweep` (corners sit up to ~56 mm from origin).
        let dx = -r;
        let mut path_parts = vec![
            line([r + dx, 0.0, 0.0], [40.0 - r + dx, 0.0, 0.0]),
            arc([40.0 - r + dx, r, 0.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]),
            line([40.0 + dx, r, 0.0], [40.0 + dx, 40.0 - r, 0.0]),
            arc(
                [40.0 - r + dx, 40.0 - r, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            ),
            line([40.0 - r + dx, 40.0, 0.0], [r + dx, 40.0, 0.0]),
            arc([r + dx, 40.0 - r, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
            line([dx, 40.0 - r, 0.0], [dx, r, 0.0]),
            arc([r + dx, r, 0.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ];
        let path = BSplineCurve::create_by_joining(&mut path_parts, None).unwrap();

        // Axially offset lip profile with a 0.5 mm arc (z = 28..31.55 mm along the arc axis Z).
        let pt = |u: f64, v: f64| [0.0, u, -v];
        let a = [0.25, -28.0];
        let b = [2.85, -28.0];
        let c = [2.15, -28.7];
        let d = [2.15, -30.5];
        let e = [1.103_553_390_593_274_2, -31.546_446_609_406_708];
        let f = [0.25, -31.192_893_218_813_445];
        let lip_cx = 0.75_f64;
        let lip_cy = -31.192_893_218_813_435_f64;
        let ex = Vec3::new(0.0, (e[0] - lip_cx) * 2.0, -(e[1] - lip_cy) * 2.0);
        let ey = Vec3::new(0.0, -(e[1] - lip_cy) * 2.0, -(e[0] - lip_cx) * 2.0);
        let lip_arc = Ellipse::new_circle(
            &k,
            Point3::new(0.0, lip_cx, -lip_cy),
            ex,
            ey,
            Extent1d::from_min_max(0.0, (3.0 * FRAC_PI_2 / 2.0).to_degrees()),
            0.5,
            &EllipseOptions::default(),
        )
        .unwrap();
        let curves = vec![
            Curve::from(line(pt(a[0], a[1]), pt(b[0], b[1]))),
            Curve::from(line(pt(b[0], b[1]), pt(c[0], c[1]))),
            Curve::from(line(pt(c[0], c[1]), pt(d[0], d[1]))),
            Curve::from(line(pt(d[0], d[1]), pt(e[0], e[1]))),
            Curve::from(lip_arc.base),
            Curve::from(line(pt(f[0], f[1]), pt(a[0], a[1]))),
        ];
        let mut comps =
            CompositeCurve::build_composites_from_curves(&k, curves, ZONE_TOL_3D, 0.0).unwrap();
        let profile = comps.composites.remove(0).make_composite_nurb().unwrap();

        let (sweep, net) =
            ProceduralSweep::create_path_exact(&profile, &path, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        assert!(
            sweep.bound() <= ZONE_TOL_3D,
            "exact rounded-square sweep must certify within ZONE_TOL_3D ({ZONE_TOL_3D:e}), got {:e}",
            sweep.bound()
        );
        let grid = net.control_point_net().unwrap();
        assert_eq!(
            grid.u_count, 17,
            "8 quadratic path spans need 17 u control points"
        );
    }

    /// SolidCraft #26253: the exact net of a 6 x 20 rectangle swept round a closed cross of
    /// lines and twelve R6 quarter arcs certifies within `ZONE_TOL_3D` wherever the cross sits.
    /// The path's derivative bounds are taken about a point of each span and the cells are
    /// refined against the part's own size, so the cross 100 mm out and the same cross moved
    /// a further 1000 mm certify the same bound, up to the rounding floor that grows with the
    /// coordinates.
    #[test]
    fn path_exact_bound_does_not_grow_with_the_paths_distance_from_the_origin() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::geom::extent1d::Extent1d;
        use crate::geom::tol::ZONE_TOL_3D;
        use crate::kernel::KernelOptions;

        let k = Kernel::new(&KernelOptions::default());
        let r = 6.0_f64;
        let (a, b) = (20.0_f64, 60.0_f64);
        // a plus sign, arms 2a wide reaching b from its centre, counter-clockwise from the
        // start of its first edge (+X): four concave and eight convex corners
        let corners = [
            [a, -a],
            [b, -a],
            [b, a],
            [a, a],
            [a, b],
            [-a, b],
            [-a, a],
            [-b, a],
            [-b, -a],
            [-a, -a],
            [-a, -b],
            [a, -b],
        ];
        let sweep_at = |cx: f64| {
            let p = |x: f64, y: f64| Point3::new(cx + x, y, 0.0);
            let line = |s: Point3, e: Point3| BSplineCurve::create_line_segment(3, s, e).unwrap();
            let n = corners.len();
            let corner = |i: usize| corners[i % n];
            let dir = |i: usize| {
                let (s, e) = (corner(i), corner(i + 1));
                let l = det::hypot(e[0] - s[0], e[1] - s[1]);
                [(e[0] - s[0]) / l, (e[1] - s[1]) / l]
            };
            let mut parts = Vec::new();
            for i in 0..n {
                // edge i, trimmed by r at both ends, then the arc round corner i + 1
                let (s, e, d1, d2) = (corner(i), corner(i + 1), dir(i), dir(i + 1));
                parts.push(line(
                    p(s[0] + r * d1[0], s[1] + r * d1[1]),
                    p(e[0] - r * d1[0], e[1] - r * d1[1]),
                ));
                let c = p(e[0] - r * (d1[0] - d2[0]), e[1] - r * (d1[1] - d2[1]));
                let arc = Ellipse::new_circle(
                    &k,
                    c,
                    Vec3::new(-d2[0], -d2[1], 0.0),
                    Vec3::new(d1[0], d1[1], 0.0),
                    Extent1d::from_min_max(0.0, 90.0),
                    r,
                    &EllipseOptions::default(),
                )
                .unwrap();
                parts.push(arc.base);
            }
            let path = BSplineCurve::create_by_joining(&mut parts, None).unwrap();
            // the 6 x 20 rectangle across the path's start, which runs along +X, in the
            // coordinates of the frame there (as `curve_sweep` gives it)
            let q = |u: f64, v: f64| Point3::new(0.0, u, v);
            let mut sides = vec![
                line(q(-3.0, 0.0), q(3.0, 0.0)),
                line(q(3.0, 0.0), q(3.0, 20.0)),
                line(q(3.0, 20.0), q(-3.0, 20.0)),
                line(q(-3.0, 20.0), q(-3.0, 0.0)),
            ];
            let profile = BSplineCurve::create_by_joining(&mut sides, None).unwrap();
            ProceduralSweep::create_path_exact(&profile, &path, Vec3::new(0.0, 0.0, 1.0)).unwrap()
        };

        let (near, net) = sweep_at(100.0);
        let (far, _) = sweep_at(1100.0);
        assert_eq!(
            net.control_point_net().unwrap().u_count,
            49,
            "24 quadratic path spans need 49 u control points"
        );
        for (at, s) in [("100 mm", &near), ("1100 mm", &far)] {
            assert!(
                s.bound() <= ZONE_TOL_3D,
                "the cross {at} out certifies within ZONE_TOL_3D ({ZONE_TOL_3D:e}), got {:e}",
                s.bound()
            );
        }
        // what moving may add: the far net's rounding floor (coordinates under 1200 mm, the
        // profile within 21 mm of the path) and as much again for rounding its cells' terms
        let floor = path::rounding_floor(2.0 * 1200.0, 2.0 * 21.0);
        assert!(
            far.bound() <= near.bound() + floor,
            "moving the cross 1000 mm keeps its bound: {:e} near, {:e} far",
            near.bound(),
            far.bound()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
