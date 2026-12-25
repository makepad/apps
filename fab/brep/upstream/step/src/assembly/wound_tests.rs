
    use super::*;

    /// A straight pcurve from `a` to `b` in the form's (u, v).
    fn line(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline { knots: vec![0.0, 0.0, 1.0, 1.0], points: vec![a, b] }
    }

    fn polygon(corners: &[[f64; 2]]) -> Vec<Curve2> {
        (0..corners.len()).map(|i| line(corners[i], corners[(i + 1) % corners.len()])).collect()
    }

    /// A two-turn strip (a thread's flank: the band between two helices, v rising by 1 a turn) with
    /// a hole in its second turn. The hole's pcurves come in the first turn's u, as an angle does;
    /// it goes where the strip is: at the height it has, the strip is there on the second turn
    /// only, not on the first.
    #[test]
    fn a_hole_goes_on_the_turn_of_the_strip_it_is_inside() {
        let strip = polygon(&[[0.0, 0.0], [8.0, 2.0], [8.0, 3.0], [0.0, 1.0]]);
        let hole = polygon(&[[0.5, 1.4], [0.75, 1.4], [0.75, 1.6], [0.5, 1.6]]);
        let loops = vec![vec![(0, true), (1, true), (2, true), (3, true)], vec![(4, true), (5, true), (6, true), (7, true)]];
        let mut pcs = vec![strip, hole];
        unwind(&loops, &mut pcs, [0.0, 8.0]).unwrap();
        let start = solidcore_ops::pcurve::eval(&pcs[1][0], 0.0).unwrap();
        assert!((start[0] - 4.5).abs() < 1e-12 && (start[1] - 1.4).abs() < 1e-12, "{start:?}");
        let outer = solidcore_ops::pcurve::eval(&pcs[0][0], 0.0).unwrap();
        assert!(outer[0].abs() < 1e-12, "{outer:?}");
    }

    /// A frame that lies along no coordinate axis, as a part's holes do: its origin and its
    /// x, y and z axes.
    fn oblique() -> [Vec3; 4] {
        let z = Vec3::new(-0.384, 0.923, 0.02).normalized().unwrap();
        let x = Vec3::new(0.3, 0.1, 1.0).cross(z).normalized().unwrap();
        [Vec3::new(141.1, 21.6, 20.6), x, z.cross(x), z]
    }

    /// A helix as CAD systems write one: rational quadratic arcs of a sixth of a turn each (a
    /// circle's arc seen along the axis, the height rising evenly through the control points),
    /// `spans` of them over the parameter 0 to 1, about the z axis of `frame`.
    fn helix([o, x, y, z]: [Vec3; 4], radius: f64, pitch: f64, spans: usize) -> BCurve {
        let step = TAU / 6.0;
        let weight = det::cos(0.5 * step);
        let at = |turn: f64, r: f64, w: f64| {
            let p = o + x * (r * det::cos(turn)) + y * (r * det::sin(turn)) + z * (pitch * turn / TAU);
            [w * p.x, w * p.y, w * p.z, w]
        };
        let mut knots = vec![0.0; 3];
        let mut homogeneous = vec![at(0.0, radius, 1.0)];
        for i in 0..spans {
            let start = step * i as f64;
            homogeneous.push(at(start + 0.5 * step, radius / weight, weight));
            homogeneous.push(at(start + step, radius, 1.0));
            let knot = if i + 1 == spans { 1.0 } else { (i + 1) as f64 / spans as f64 };
            knots.extend([knot, knot]);
        }
        knots.push(1.0);
        BCurve::RationalSpline { knots, homogeneous }
    }

    /// A thread's helix on its cylinder, over most of its eleven turns. A piece that holds a
    /// boundary of the form's quarters is cut there, and the cut lands a rounding to one side of
    /// the boundary. Where the enclosure of the angle's rate over the piece up to the cut is too
    /// wide to say the angle runs one way (it is, about an axis along no coordinate axis), that
    /// piece was judged to hold the boundary again and cut at the same place, thirty times, and
    /// the face was refused ("takes more than 4000 pieces"). It is halved instead, and the
    /// pcurve is made.
    #[test]
    fn a_piece_cut_at_a_quarter_boundary_is_not_cut_there_again() {
        let (radius, pitch, spans) = (4.2, 1.25, 66);
        let frame = oblique();
        let [o, x, y, z] = frame;
        let label = BSurface::Cylinder { frame: solidcore_record::brep::Frame { origin: o.into(), x_axis: x.into(), y_axis: y.into() }, radius };
        let curve = helix(frame, radius, pitch, spans);
        let on = CurveEval::new(&curve).unwrap();
        // The angle the helix is at, counting its turns, and its height.
        let place = |t: f64| {
            let d = on.point(t).unwrap() - o;
            assert!((det::hypot(d.dot(x), d.dot(y)) - radius).abs() < 1e-9, "off the cylinder at {t}");
            let about = spans as f64 / 6.0 * TAU * t;
            let angle = det::atan2(d.dot(y), d.dot(x));
            (angle + TAU * ((about - angle) / TAU).round(), d.dot(z))
        };
        for interval in [[0.0176, 0.7958], [0.0855, 0.877], [0.0, 1.0]] {
            let pc = pcurve(&label, &curve, interval, 0.02).unwrap_or_else(|e| panic!("{interval:?}: {e}"));
            let [a, b] = pc.interval().unwrap();
            let (start, end) = (solidcore_ops::pcurve::eval(&pc, a).unwrap(), solidcore_ops::pcurve::eval(&pc, b).unwrap());
            let ((from, low), (to, high)) = (place(interval[0]), place(interval[1]));
            // It runs the turns the helix does, and rises as it does.
            assert!(((end[0] - start[0]) - (form::param(to) - form::param(from))).abs() < 1e-9, "{interval:?}: {start:?} to {end:?}");
            assert!(((end[1] - start[1]) - (high - low)).abs() < 1e-9, "{interval:?}: {start:?} to {end:?}");
        }
    }

    /// The same hole low in the strip is on its first turn.
    #[test]
    fn a_hole_low_in_the_strip_stays_on_the_first_turn() {
        let strip = polygon(&[[0.0, 0.0], [8.0, 2.0], [8.0, 3.0], [0.0, 1.0]]);
        let hole = polygon(&[[0.5, 0.4], [0.75, 0.4], [0.75, 0.6], [0.5, 0.6]]);
        let loops = vec![vec![(0, true), (1, true), (2, true), (3, true)], vec![(4, true), (5, true), (6, true), (7, true)]];
        let mut pcs = vec![strip, hole];
        unwind(&loops, &mut pcs, [0.0, 8.0]).unwrap();
        let start = solidcore_ops::pcurve::eval(&pcs[1][0], 0.0).unwrap();
        assert!((start[0] - 0.5).abs() < 1e-12, "{start:?}");
    }

    /// #21750: a piece that starts a hair (1e-15) off the axis has its angle's rate enclosed
    /// within about ±5e29, so its angle range spans more quarters than an f64 counter can step.
    #[test]
    fn a_piece_whose_angle_range_spans_more_quarters_than_a_float_can_count_is_unbounded() {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let ax = Axis {
                origin: Vec3::new(0.0, 0.0, 0.0),
                x: Vec3::new(1.0, 0.0, 0.0),
                y: Vec3::new(0.0, 1.0, 0.0),
                z: Vec3::new(0.0, 0.0, 1.0),
                radius: Box::new(|_| 1.0),
            };
            for i in 0..32 {
                let gap = 1e-15 * (1.0 + f64::from(i) / 32.0);
                let source = Source::Line { start: [gap, gap, 0.0], direction: [1.0, 1.0, 0.0] };
                let end = |t: f64| End { t, theta: det::atan2(gap + t, gap + t), u: 0.0, v: 0.0, du: 0.0, dv: 0.0, d_theta: 0.0 };
                let verdict = match lift_bound(&ax, &source, [end(0.0), end(1.0)]) {
                    Ok(Verdict::Unbounded) => "unbounded".to_string(),
                    Ok(Verdict::Kink(at)) => format!("a kink at {at}"),
                    Ok(Verdict::Within(bound)) => format!("within {bound}"),
                    Err(e) => e,
                };
                send.send((gap, verdict)).unwrap();
            }
        });
        for _ in 0..32 {
            let (gap, verdict) = receive.recv_timeout(std::time::Duration::from_secs(20)).expect("lift_bound did not return within 20 s");
            assert_eq!(verdict, "unbounded", "gap {gap}");
        }
    }

    /// A range that starts near its piece and only ends past the counter (a rate enclosed
    /// lopsidedly) still gives the first boundary inside it, as on main.
    #[test]
    fn a_range_that_only_ends_past_the_float_counter_still_gives_its_first_quarter_boundary() {
        let kink = |lo: f64, hi: f64| match quarter_boundary(Ivl::new(lo, hi)) {
            Some(Verdict::Kink(at)) => Some(at),
            _ => None,
        };
        assert_eq!(kink(-3.0, 1e30), Some(-FRAC_PI_2));
        assert_eq!(kink(-3.0, f64::INFINITY), Some(-FRAC_PI_2));
        assert_eq!(kink(0.1, 2e16), Some(FRAC_PI_2));
        assert!(matches!(quarter_boundary(Ivl::new(-1e30, -3.0)), Some(Verdict::Unbounded)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
