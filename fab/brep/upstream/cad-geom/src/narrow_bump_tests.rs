
    use super::{Along, FlatSide, narrow_bump};

    /// A wall 8 long and 10 high on y = 0, `n` points along it, those in `raised` 0.3 off.
    fn wall(n: usize, raised: &[usize]) -> Vec<[f64; 3]> {
        (0..n)
            .flat_map(|i| {
                let y = if raised.contains(&i) { 0.3 } else { 0.0 };
                let x = 8.0 * i as f64 / (n - 1) as f64;
                [[x, y, 0.0], [x, y, 10.0]]
            })
            .collect()
    }

    /// One raised point of 201 is a narrow bump, on the wall's plane half way up at that point;
    /// however low, down to the tolerance.
    #[test]
    fn a_raised_point_in_a_straight_side_is_found_where_it_is() {
        let at = narrow_bump(&wall(201, &[71]), [201, 2], 1e-6).unwrap();
        for (got, want) in at.into_iter().zip([2.84, 0.0, 5.0]) {
            assert!((got - want).abs() < 1e-12, "{at:?}");
        }
        assert_eq!(narrow_bump(&wall(201, &[71]), [201, 2], 0.3), None);
    }

    /// A flat wall has none, nor has one curved along much of its length or at its end, and a net
    /// that doesn't match its count tells nothing.
    #[test]
    fn a_flat_or_a_curved_face_has_none() {
        assert_eq!(narrow_bump(&wall(201, &[]), [201, 2], 1e-6), None);
        let much: Vec<usize> = (60..90).collect();
        assert_eq!(narrow_bump(&wall(201, &much), [201, 2], 1e-6), None);
        assert_eq!(narrow_bump(&wall(5, &[2]), [5, 2], 1e-6), None);
        assert_eq!(narrow_bump(&wall(201, &[71]), [200, 2], 1e-6), None);
        assert_eq!(narrow_bump(&[], [0, 0], 1e-6), None);
    }

    /// A wall on y = 0 that rises to `height` over one span of 200, a parabola 0 at both its ends,
    /// is off the plane by any less than that, only where it is the face; its edges tell nothing.
    #[test]
    fn a_bump_within_one_knot_span_leaves_the_plane() {
        let side = FlatSide {
            normal: [0.0, 1.0, 0.0],
            point: [3.0, 0.0, 1.0],
        };
        let knots: Vec<f64> = (0..=200).map(f64::from).collect();
        let along = Along {
            knots: &knots,
            domain: [0.0, 200.0],
            degree: 2,
        };
        let up = Along {
            knots: &[0.0, 0.0, 10.0, 10.0],
            domain: [0.0, 10.0],
            degree: 1,
        };
        let wall = |height: f64| {
            move |[u, v]: [f64; 2]| {
                let t = u - 71.0;
                let y = if (0.0..=1.0).contains(&t) {
                    4.0 * height * t * (1.0 - t)
                } else {
                    0.0
                };
                Some([0.04 * u, y, v])
            }
        };
        for height in [0.3, 0.003, 3e-6] {
            assert!(side.left_by([along, up], 1e-6, wall(height), |_| true));
            assert!(!side.left_by([along, up], 1e-6, wall(height), |[x, _, _]| x > 4.0));
        }
        assert!(!side.left_by([along, up], 1e-6, wall(1e-6), |_| true));
        // (a face that starts past the bump)
        let past = Along {
            domain: [72.0, 200.0],
            ..along
        };
        assert!(!side.left_by([past, up], 1e-6, wall(0.3), |_| true));
        assert!(side.holds(&[[0.0, 0.0, 0.0], [8.0, 1e-7, 10.0]], 1e-6));
        assert!(!side.holds(&[[0.0, 0.0, 0.0], [8.0, 1e-5, 10.0]], 1e-6));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
