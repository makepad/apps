
    use super::*;

    #[allow(clippy::unnecessary_wraps)] // chord_copies takes a path that may end
    fn line(d: f64) -> Option<Vec3> {
        Some(Vec3::new(d, 0.0, 0.0))
    }

    /// A circle of radius `r` about the origin in the XY plane, from (r, 0, 0) anticlockwise.
    fn circle(r: f64) -> impl Fn(f64) -> Option<Vec3> {
        move |d: f64| Some(Vec3::new(r * det::cos(d / r), r * det::sin(d / r), 0.0))
    }

    fn circle_tangent(r: f64) -> impl Fn(f64) -> Option<Vec3> {
        move |d: f64| Some(Vec3::new(-det::sin(d / r), det::cos(d / r), 0.0))
    }

    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    #[test]
    fn straight_run_spaces_copies_by_the_step() {
        let x = Some(Vec3::new(1.0, 0.0, 0.0));
        let copies = chord_copies(line, |_| x, Z, true, 2.0, 5.0, 4, None).unwrap();
        assert_eq!(copies.len(), 3);
        for (i, c) in copies.iter().enumerate() {
            let k = (i + 1) as f64;
            assert!((c.station - (2.0 + 5.0 * k)).abs() < 1e-9, "{c:?}");
            assert!(
                (c.offset.x - 5.0 * k).abs() < 1e-9 && c.offset.y.abs() < 1e-12,
                "{c:?}"
            );
            assert!(c.turn.abs() < 1e-9, "{c:?}");
        }
    }

    #[test]
    fn a_bend_takes_twice_the_half_angle_arc_per_copy() {
        // Each chord of 6 on a circle of radius 10 spans 2 asin(0.3) of turn.
        let (r, step) = (10.0_f64, 6.0_f64);
        let half = det::asin(step / (2.0 * r));
        let copies =
            chord_copies(circle(r), circle_tangent(r), Z, true, 0.0, step, 4, None).unwrap();
        for (i, c) in copies.iter().enumerate() {
            let k = (i + 1) as f64;
            assert!((c.station - 2.0 * r * half * k).abs() < 1e-9, "{c:?}");
            // The copy's start is the chord `step` from the previous one's.
            let p = Vec3::new(r, 0.0, 0.0) + c.offset;
            let q = circle(r)(2.0 * r * half * (k - 1.0)).unwrap();
            assert!((p.distance(q) - step).abs() < 1e-9, "{c:?}");
            // Every copy turns by one chord's angle more than the one before.
            assert!((c.turn - 2.0 * half * k).abs() < 1e-9, "{c:?}");
        }
    }

    #[test]
    fn copies_without_orient_are_only_moved() {
        let copies = chord_copies(
            circle(10.0),
            circle_tangent(10.0),
            Z,
            false,
            0.0,
            6.0,
            3,
            None,
        )
        .unwrap();
        assert!(copies.iter().all(|c| c.turn == 0.0));
    }

    #[test]
    fn an_open_path_refuses_copies_past_its_end() {
        let end = |d: f64| Some(Vec3::new(d.min(12.0), 0.0, 0.0));
        let x = |_| Some(Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(
            chord_copies(end, x, Z, true, 0.0, 5.0, 4, Some(12.0)),
            Err(ChordStepError::PastEnd)
        );
        // Three copies fit: starts 0, 5, 10.
        assert_eq!(
            chord_copies(end, x, Z, true, 0.0, 5.0, 3, Some(12.0)).map(|c| c.len()),
            Ok(2)
        );
    }

    #[test]
    fn a_point_within_reach_between_two_whole_steps_is_found() {
        // (0,0) to (8,0) to (8,8) to (4,8), 20 long: the point 14 along, (8,6), is 10 from the
        // start, though the points 10 and 20 along are both nearer than 10.
        let corners = [(0.0, 0.0), (8.0, 0.0), (8.0, 8.0), (4.0, 8.0)];
        let path = move |d: f64| {
            let mut left = d.clamp(0.0, 20.0);
            for w in corners.windows(2) {
                let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                let len: f64 = Vec3::new(x1 - x0, y1 - y0, 0.0).distance(Vec3::new(0.0, 0.0, 0.0));
                if left <= len {
                    let t = left / len;
                    return Some(Vec3::new(x0 + t * (x1 - x0), y0 + t * (y1 - y0), 0.0));
                }
                left -= len;
            }
            Some(Vec3::new(4.0, 8.0, 0.0))
        };
        let s = next_station(&path, 0.0, 10.0, Some(20.0)).unwrap();
        assert!((s - 14.0).abs() < 1e-9, "{s}");
    }

    #[test]
    fn a_step_wider_than_the_bend_is_too_tight() {
        // No two points of a circle of radius 2 are 5 apart.
        let r = chord_copies(circle(2.0), circle_tangent(2.0), Z, true, 0.0, 5.0, 2, None);
        assert_eq!(r, Err(ChordStepError::TooTight));
    }

    #[test]
    fn hostile_input_is_refused_not_a_panic() {
        let nan = |_| Some(Vec3::new(f64::NAN, 0.0, 0.0));
        let x = |_| Some(Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(
            chord_copies(nan, x, Z, true, 0.0, 5.0, 3, None),
            Err(ChordStepError::Invalid)
        );
        assert_eq!(
            chord_copies(line, x, Z, true, 0.0, f64::NAN, 3, None),
            Err(ChordStepError::Invalid)
        );
        assert_eq!(
            chord_copies(line, x, Z, true, 0.0, -1.0, 3, None),
            Err(ChordStepError::Invalid)
        );
        assert_eq!(
            chord_copies(|_| None, x, Z, true, 0.0, 5.0, 3, None),
            Err(ChordStepError::Invalid)
        );
        assert_eq!(
            chord_copies(line, x, Z, true, 0.0, 5.0, 0, None),
            Ok(Vec::new())
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
