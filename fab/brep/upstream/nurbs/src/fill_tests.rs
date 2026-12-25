
    use super::*;
    use cad_geom::det::DetMath;

    /// The closed polygon through `corners` in space, side `k` from corner `k` to `k+1`.
    fn polygon3(corners: &[Vec3]) -> impl FnMut(usize, f64) -> Option<Vec3> + '_ {
        move |k, t| {
            let n = corners.len();
            Some(corners.get(k)?.lerp(*corners.get((k + 1) % n)?, t))
        }
    }

    /// The polygon `corners` in the plane, lifted by `z(x, y)` all along.
    fn lifted<'a>(corners: &'a [[f64; 2]], z: &'a dyn Fn(f64, f64) -> f64) -> impl FnMut(usize, f64) -> Option<Vec3> + 'a {
        move |k, t| {
            let n = corners.len();
            let (a, b) = (corners.get(k)?, corners.get((k + 1) % n)?);
            let (x, y) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
            Some(Vec3::new(x, y, z(x, y)))
        }
    }

    fn ring(n: usize, r: f64) -> Vec<[f64; 2]> {
        (0..n).map(|k| k as f64 * std::f64::consts::TAU / n as f64).map(|a| [r * a.det_cos(), r * a.det_sin()]).collect()
    }

    /// The farthest the surface is from `z` over the polygon's inside (sampled on a grid).
    fn off_inside(f: &LoopFill, corners: &[[f64; 2]], z: &dyn Fn(f64, f64) -> f64) -> f64 {
        // (solidcraft-geom's test took the app's `Ring::contains`; this crate's own even-odd test
        // gives the same answer inside the convex test polygons)
        let inside = |x: f64, y: f64| inside_loop([x, y], corners);
        let s = &f.surface;
        let [du, dv] = s.domain();
        let mut worst = 0.0f64;
        for i in 0..=40 {
            for j in 0..=40 {
                let (u, v) = ((du[0] + (du[1] - du[0]) * i as f64 / 40.0).min(du[1]), (dv[0] + (dv[1] - dv[0]) * j as f64 / 40.0).min(dv[1]));
                let p = s.eval(u, v).unwrap();
                if inside(p.x, p.y) {
                    worst = worst.max((p.z - z(p.x, p.y)).abs());
                }
            }
        }
        worst
    }

    #[test]
    fn planes_are_reproduced_and_rims_of_quadrics_are_filled_closely() {
        // A tilted plane over a hexagon: the smoothness energy vanishes on it, so the fill is it.
        let hex = ring(6, 10.0);
        let plane = |x: f64, y: f64| 0.3 * x - 0.2 * y + 1.0;
        let f = fill_loop(6, &mut lifted(&hex, &plane), 1e-6, 0.0).unwrap();
        let inside = off_inside(&f, &hex, &plane);
        eprintln!("plane: deviation {:e}, inside off by {inside:e}, {} evaluations", f.deviation, f.evaluations);
        assert!(f.deviation <= 1e-6 && inside < 1e-9);
        // A saddle and a dome: the least-bending fill through the rim is not the quadric (only
        // planes are reproduced), but stays near it (the plate is free to turn at the rim).
        let saddle = |x: f64, y: f64| 0.05 * x * y;
        let dome = |x: f64, y: f64| 3.0 - 0.02 * (x * x + y * y);
        for (name, z, bound) in [("saddle", &saddle as &dyn Fn(f64, f64) -> f64, 0.1), ("dome", &dome, 1.0)] {
            let f = fill_loop(6, &mut lifted(&hex, z), 2e-5, 0.0).unwrap();
            let inside = off_inside(&f, &hex, z);
            eprintln!("{name}: deviation {:e}, inside off by {inside:e}", f.deviation);
            assert!(f.deviation <= 2e-5 && inside < bound, "{name}: {inside}");
        }
    }

    #[test]
    fn concave_loops_fill_and_the_result_does_not_depend_on_where_the_loop_starts() {
        // A dart, an arrow-head pentagon and a plus, on a cylinder.
        let z = |x: f64, _: f64| 50.0 - (1600.0 - x * x).sqrt();
        let dart = vec![[0.0, 0.0], [20.0, -10.0], [8.0, 0.0], [20.0, 10.0]];
        let arrow = vec![[0.0, 0.0], [10.0, -8.0], [10.0, -3.0], [20.0, 0.0], [10.0, 3.0]];
        let plus = vec![
            [-3.0, -9.0],
            [3.0, -9.0],
            [3.0, -3.0],
            [9.0, -3.0],
            [9.0, 3.0],
            [3.0, 3.0],
            [3.0, 9.0],
            [-3.0, 9.0],
            [-3.0, 3.0],
            [-9.0, 3.0],
            [-9.0, -3.0],
            [-3.0, -3.0],
        ];
        let flat_corner = vec![[-10.0, -10.0], [0.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
        for (name, c) in [("dart", dart), ("arrow", arrow), ("plus", plus), ("flat corner", flat_corner)] {
            let n = c.len();
            let f = fill_loop(n, &mut lifted(&c, &z), 1e-4, 0.0).unwrap();
            let inside = off_inside(&f, &c, &z);
            eprintln!("{name}: deviation {:e}, inside off the cylinder by {inside:e}, {} evaluations", f.deviation, f.evaluations);
            // The least-bending fill, not the cylinder: within a few tenths of a millimetre of it.
            assert!(f.deviation <= 1e-4 && inside < 0.2, "{name}: {inside}");
            // The same loop from another corner and the other way round.
            let mut back = c.clone();
            back.rotate_left(2);
            back.reverse();
            let g = fill_loop(n, &mut lifted(&back, &z), 1e-4, 0.0).unwrap();
            assert_ne!(f.counter_clockwise, g.counter_clockwise);
            for (x, y) in [(4.0, 0.0), (6.0, 1.0), (5.0, -1.0)] {
                let p = Vec3::new(x, y, z(x, y));
                let gap = f.point_over(p).unwrap().dist(g.point_over(p).unwrap());
                assert!(gap < 1e-7, "{name}: {gap}");
            }
        }
    }

    #[test]
    fn the_fill_is_the_same_at_any_size_and_place() {
        // The arrow on the cylinder, scaled by 100 and by 1/100, turned and moved: the same fill,
        // scaled and moved alike.
        let z = |x: f64, _: f64| 50.0 - (1600.0 - x * x).sqrt();
        let arrow = [[0.0, 0.0], [10.0, -8.0], [10.0, -3.0], [20.0, 0.0], [10.0, 3.0]];
        let f = fill_loop(5, &mut lifted(&arrow, &z), 1e-4, 0.0).unwrap();
        let axis = Vec3::new(1.0, -2.0, 0.5).normalized().unwrap();
        let shift = Vec3::new(30.0, -12.0, 7.0);
        for scale in [100.0, 0.01] {
            let place = |p: Vec3| {
                // Scaled, turned by 0.9 about `axis` (Rodrigues), moved.
                let p = p * scale;
                let (c, s) = (0.9f64.det_cos(), 0.9f64.det_sin());
                p * c + axis.cross(p) * s + axis * (axis.dot(p) * (1.0 - c)) + shift * scale
            };
            let mut moved = |k: usize, t: f64| lifted(&arrow, &z)(k, t).map(place);
            let g = fill_loop(5, &mut moved, 1e-4 * scale, 0.0).unwrap();
            let mut worst = 0.0f64;
            for (x, y) in [(4.0, 0.0), (6.0, 1.0), (5.0, -1.0), (9.0, -2.0), (12.0, 0.5)] {
                let p = Vec3::new(x, y, z(x, y));
                worst = worst.max(g.point_over(place(p)).unwrap().dist(place(f.point_over(p).unwrap())) / scale);
            }
            eprintln!("arrow scaled by {scale}, turned and moved: {} evaluations, surfaces apart by {worst:e} (relative)", g.evaluations);
            assert!(worst < 1e-7, "scale {scale}: {worst}");
        }
    }

    #[test]
    fn a_long_narrow_slot_fills() {
        // A 200 × 1 mm slot on a cylinder of radius 300 running along it.
        let z = |x: f64, _: f64| 300.0 - (90_000.0 - (x - 100.0) * (x - 100.0)).sqrt();
        let slot = [[0.0, 0.0], [200.0, 0.0], [200.0, 1.0], [0.0, 1.0]];
        let f = fill_loop(4, &mut lifted(&slot, &z), 2e-4, 0.0).unwrap();
        let inside = off_inside(&f, &slot, &z);
        eprintln!("slot: deviation {:e}, inside off the cylinder by {inside:e}, {} evaluations", f.deviation, f.evaluations);
        assert!(f.deviation <= 2e-4 && inside < 1e-2);
    }

    #[test]
    fn loops_that_do_not_bound_a_height_field_are_refused() {
        let unsupported = |r: SplineResult<LoopFill>| matches!(r, Err(SplineError::Unsupported(_)));
        let flat = |_: f64, _: f64| 0.0;
        // A figure eight (lobes of different sizes).
        let eight = [[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 6.0]];
        assert!(unsupported(fill_loop(4, &mut lifted(&eight, &flat), 1e-4, 0.0)));
        // A loop with a vertical spike in it (up along the normal and down again).
        let spike = [
            Vec3::ZERO,
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(10.0, 10.0, 0.0),
            Vec3::new(5.0, 10.0, 0.0),
            Vec3::new(5.0, 10.0, 3.0),
            Vec3::new(5.0, 10.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
        ];
        assert!(unsupported(fill_loop(7, &mut polygon3(&spike), 1e-4, 0.0)));
        // A loop that runs back over itself.
        let back = [[0.0, 0.0], [10.0, 0.0], [4.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert!(unsupported(fill_loop(5, &mut lifted(&back, &flat), 1e-4, 0.0)));
        // A loop too wavy for one surface.
        let wavy = |x: f64, y: f64| (x * 9.0).det_sin() * (y * 7.0).det_cos();
        assert!(unsupported(fill_loop(64, &mut lifted(&ring(64, 10.0), &wavy), 1e-6, 0.0)));
    }

    #[test]
    fn hostile_loops_are_refused() {
        let flat = |_: f64, _: f64| 0.0;
        let five = ring(5, 10.0);
        assert!(fill_loop(0, &mut lifted(&five, &flat), 1e-4, 0.0).is_err());
        assert!(fill_loop(5, &mut |_, _| Some(Vec3::X), 1e-4, 0.0).is_err(), "no area");
        assert!(fill_loop(5, &mut |_, _| None, 1e-4, 0.0).is_err());
        assert!(fill_loop(5, &mut |k, t| Some(Vec3::new(k as f64, t, f64::NAN)), 1e-4, 0.0).is_err());
        assert!(fill_loop(5, &mut lifted(&five, &flat), 0.0, 0.0).is_err() && fill_loop(5, &mut lifted(&five, &flat), f64::NAN, 0.0).is_err());
        assert!(fill_loop(10_000, &mut lifted(&five, &flat), 1e-4, 0.0).is_err());
        let huge = |x: f64, y: f64| (x * y) * 1e300;
        let _ = fill_loop(5, &mut lifted(&five, &huge), 1e-4, 0.0);
        let tiny: Vec<[f64; 2]> = five.iter().map(|p| [p[0] * 1e-300, p[1] * 1e-300]).collect();
        let _ = fill_loop(5, &mut lifted(&tiny, &flat), 1e-4, 0.0);
        let big: Vec<[f64; 2]> = five.iter().map(|p| [p[0] * 1e300, p[1] * 1e300]).collect();
        let _ = fill_loop(5, &mut lifted(&big, &flat), 1e-4, 0.0);
    }

    /// A patch whose rim is a dome: the crown fills its middle by `crown` times the loop's size
    /// and leaves the loop — the body's own edges — exactly where it was.
    #[test]
    fn a_crown_fills_the_middle_of_a_patch_and_leaves_its_loop_alone() {
        let hex = ring(6, 10.0);
        let dome = |x: f64, y: f64| 3.0 - 0.02 * (x * x + y * y);
        let plain = fill_loop(6, &mut lifted(&hex, &dome), 2e-5, 0.0).unwrap();
        // Crown 0 is the fit as it was: no refinement, no bump, nothing moved.
        assert_eq!((plain.crown, plain.crowned, plain.crown_drift), (0.0, 0, 0.0));
        assert_eq!(plain.surface.count(), [19, 17], "crown 0 keeps the fitted net (16 × 14 spans)");
        let crown = 0.25;
        let full = fill_loop(6, &mut lifted(&hex, &dome), 2e-5, crown).unwrap();
        assert!(full.crowned > 0, "the crown needs room inside the loop");
        assert_eq!(full.crown_drift, 0.0, "the bump must not move the loop at all");
        assert_eq!(full.deviation, plain.deviation, "the crown must not touch the fit");
        // The middle of the box rises by `crown` times the loop's size: the bubble is 1 there.
        let [du, dv] = plain.surface.domain();
        let (uc, vc) = ((du[0] + du[1]) / 2.0, (dv[0] + dv[1]) / 2.0);
        let size = (du[1] - du[0]).det_hypot(dv[1] - dv[0]);
        let mid = |f: &LoopFill| f.surface.eval(uc, vc).unwrap_or(Vec3::ZERO);
        let bump = (mid(&full) - mid(&plain)).dot(plain.normal);
        eprintln!("crown {crown}: {} points took the bump, the middle rose by {bump} of {}", full.crowned, crown * size);
        assert!((bump - crown * size).abs() < 1e-9 * size, "the middle rose by {bump}, wanted {}", crown * size);
        // A flatter crown lowers the middle by the same.
        let flat = fill_loop(6, &mut lifted(&hex, &dome), 2e-5, -crown).unwrap();
        let dip = (mid(&flat) - mid(&plain)).dot(plain.normal);
        assert!((dip + crown * size).abs() < 1e-9 * size, "the middle fell by {dip}");
        // The loop's own points are still on the surface, as closely as they were.
        let off = |f: &LoopFill| {
            hex.iter()
                .map(|p| f.point_over(Vec3::new(p[0], p[1], dome(p[0], p[1]))).map_or(f64::INFINITY, |q| (q.z - dome(p[0], p[1])).abs()))
                .fold(0.0f64, f64::max)
        };
        assert!(off(&full) <= off(&plain) + 1e-9, "the crowned fill left the loop: {:e} against {:e}", off(&full), off(&plain));
    }

    #[test]
    fn hostile_crowns_are_refused() {
        let hex = ring(6, 10.0);
        let dome = |x: f64, y: f64| 3.0 - 0.02 * (x * x + y * y);
        for crown in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 3.01, -0.91, 1e300] {
            assert!(fill_loop(6, &mut lifted(&hex, &dome), 2e-5, crown).is_err(), "crown {crown}");
        }
        assert!(fill_loop(6, &mut lifted(&hex, &dome), 2e-5, MAX_CROWN).is_ok());
        assert!(fill_loop(6, &mut lifted(&hex, &dome), 2e-5, MIN_CROWN).is_ok());
    }

    #[test]
    fn inside_loop_classifies_points_against_a_square_and_an_l_shape() {
        // A 4x4 square: the ray cast toggles at an edge only when exactly one of its
        // endpoints has y strictly greater than the point's y, so the bottom and left
        // edges (where the point's own y matches the lower endpoint) are treated as part
        // of the inside, while the top and right edges (where it matches the higher
        // endpoint) are not. The same rule resolves the corners: only the bottom-left one,
        // which lies on two "inside" edges, counts as inside.
        let square = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        assert!(inside_loop([2.0, 2.0], &square), "the middle is inside");
        assert!(!inside_loop([6.0, 6.0], &square), "outside the box is outside");
        assert!(inside_loop([2.0, 0.0], &square), "the bottom edge is inside");
        assert!(!inside_loop([2.0, 4.0], &square), "the top edge is outside");
        assert!(inside_loop([0.0, 2.0], &square), "the left edge is inside");
        assert!(!inside_loop([4.0, 2.0], &square), "the right edge is outside");
        assert!(inside_loop([0.0, 0.0], &square), "the bottom-left corner is inside");
        assert!(!inside_loop([4.0, 0.0], &square), "the bottom-right corner is outside");
        assert!(!inside_loop([4.0, 4.0], &square), "the top-right corner is outside");
        assert!(!inside_loop([0.0, 4.0], &square), "the top-left corner is outside");

        // An L shape (the square above with its top-right quadrant missing): the notch
        // is outside even though it sits inside the square's bounding box, and every leg
        // of the L is inside.
        let l_shape = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0], [2.0, 4.0], [0.0, 4.0]];
        assert!(!inside_loop([3.0, 3.0], &l_shape), "the notch is outside");
        assert!(inside_loop([1.0, 1.0], &l_shape), "the bottom-left leg is inside");
        assert!(inside_loop([3.0, 1.0], &l_shape), "the bottom-right leg is inside");
        assert!(inside_loop([1.0, 3.0], &l_shape), "the top-left leg is inside");
    }

    #[test]
    fn segments_meet_detects_crossing_touching_and_overlapping_segments() {
        // Crossing: the square's two diagonals.
        assert!(segments_meet([0.0, 0.0], [4.0, 4.0], [0.0, 4.0], [4.0, 0.0]), "the diagonals cross");
        // Apart: neither collinear nor crossing.
        assert!(!segments_meet([0.0, 0.0], [1.0, 0.0], [5.0, 1.0], [6.0, 2.0]), "the segments are apart");
        // Sharing only an endpoint still counts as meeting: the segments are closed.
        assert!(segments_meet([0.0, 0.0], [2.0, 2.0], [2.0, 2.0], [4.0, 0.0]), "sharing an endpoint meets");
        // Collinear and overlapping (sharing the stretch from x = 2 to x = 4).
        assert!(segments_meet([0.0, 0.0], [4.0, 0.0], [2.0, 0.0], [6.0, 0.0]), "collinear and overlapping meets");
        // Collinear but apart: a gap from x = 2 to x = 3 between them.
        assert!(!segments_meet([0.0, 0.0], [2.0, 0.0], [3.0, 0.0], [5.0, 0.0]), "collinear but apart does not meet");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
