
    use super::*;

    #[test]
    fn a_face_with_aligned_corners_and_holes_is_cut_into_its_own_area() {
        // A T far from the origin, with vertices on its straight runs and two holes whose
        // corners line up with them and with each other: triangles that overlap, or lie outside
        // it, would add up to more than its area.
        let at = |x: f64, y: f64| [27_000.0 + x, -8_000.0 + y];
        let outer = vec![
            at(0., 0.),
            at(100., 0.),
            at(200., 0.),
            at(300., 0.),
            at(300., 100.),
            at(200., 100.),
            at(200., 300.),
            at(100., 300.),
            at(100., 100.),
            at(0., 100.),
        ];
        let holes = vec![
            vec![at(120., 20.), at(180., 20.), at(180., 80.), at(120., 80.)],
            vec![
                at(120., 120.),
                at(180., 120.),
                at(180., 280.),
                at(120., 280.),
            ],
        ];
        let (points, triangles) = triangulate(&outer, &holes);
        let area = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| points[i as usize]);
            turn(a, b, c) / 2.0
        };
        assert!(
            triangles.iter().all(|t| area(t) > -1e-6),
            "a triangle turns the wrong way"
        );
        let whole: f64 = triangles.iter().map(area).sum();
        assert!(
            (whole - (300.0 * 100.0 + 100.0 * 200.0 - 60.0 * 60.0 - 60.0 * 160.0)).abs() < 1e-6,
            "{whole}"
        );
        // And they hang together: every edge inside is shared by two, running opposite ways.
        let mut ways: std::collections::HashMap<(u32, u32), i32> = std::collections::HashMap::new();
        for t in &triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *ways.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        assert!(ways.values().all(|n| n.abs() <= 1));
    }

    #[test]
    fn a_face_with_corners_that_are_not_numbers_does_not_panic() {
        // A damaged file's corners: some not numbers or past any size, in faces of many sizes,
        // so that sorting them by a comparison that is not an order would be noticed.
        for n in 8..80 {
            for every in 2..6 {
                let outer: Vec<P2> = (0..n)
                    .map(|k| {
                        let a = f64::from(k) / f64::from(n) * std::f64::consts::TAU;
                        match k % every {
                            0 => [f64::NAN, 0.0],
                            1 if every > 3 => [f64::INFINITY, f64::NEG_INFINITY],
                            _ => [1000.0 * det::cos(a), 1000.0 * det::sin(a)],
                        }
                    })
                    .collect();
                let hole = vec![
                    [-100.0, -100.0],
                    [-100.0, 100.0],
                    [100.0, 100.0],
                    [100.0, -100.0],
                ];
                let _ = triangulate(&outer, &[hole]);
            }
        }
    }

    #[test]
    fn a_tilted_face_with_a_hole_keeps_its_points_and_area() {
        // A square with a square hole, standing on a slant: the triangles tile the ring.
        let tilt = |x: f64, y: f64| [x, 0.6 * y, 0.8 * y];
        let outer = vec![tilt(0., 0.), tilt(10., 0.), tilt(10., 10.), tilt(0., 10.)];
        let holes = vec![
            vec![tilt(2., 2.), tilt(2., 4.), tilt(4., 4.), tilt(4., 2.)],
            vec![tilt(5., 5.), tilt(6., 5.)],
        ];
        let (points, triangles) = triangulate_face(&outer, &holes);
        assert_eq!(points.len(), 8, "the hole of two points is left out");
        let area: f64 = triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| Vec3::from(points[i as usize]));
                (b - a).cross(c - a).length() / 2.0
            })
            .sum();
        assert!((area - 96.0).abs() < 1e-9, "{area}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
