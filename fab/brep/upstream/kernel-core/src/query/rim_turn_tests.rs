
    use super::*;
    use crate::math::det;
    use crate::nurbs::math::CPoint;

    /// The speed across (module notes): a circle of radius 2 as two rational half circles, left
    /// at `(2, 0, 0)`. Across its plane the opposite point is 4 away, straight ahead: 4. Rising out
    /// of the plane at 60°: `2 · 4 / (1 + 1/2) = 16/3`; the arc there has radius
    /// `4 / (2 sin 60°)` and its cubic's end speed `4 tan(30°) R` is the same. Straight back out of
    /// the circle there is no arc: none. A copy ten times as large: ten times each.
    #[test]
    fn the_speed_across_is_the_arcs_end_speed() {
        for k in [1.0, 10.0] {
            let half = |s: f64| {
                let h = 0.5f64.sqrt();
                let pts = [
                    [2.0, 0.0, 1.0],
                    [2.0 * h, 2.0 * h, h],
                    [0.0, 2.0, 1.0],
                    [-2.0 * h, 2.0 * h, h],
                    [-2.0, 0.0, 1.0],
                ];
                let pts = pts
                    .iter()
                    .map(|[x, y, w]| CPoint::new(s * k * x, s * k * y, 0.0, *w))
                    .collect();
                Curve::new(pts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0]).unwrap()
            };
            let (a, b) = (half(1.0), half(-1.0));
            let at = Vec3::new(2.0 * k, 0.0, 0.0);
            let y = Vec3::new(0.0, 1.0, 0.0);
            let speed = |d: Vec3| speed_across(&[&a, &b], at, y, d, 1.0, 1e-9).unwrap();
            let flat = speed(Vec3::new(-1.0, 0.0, 0.0)).unwrap();
            assert!((flat - 4.0 * k).abs() < 1e-12 * k, "{flat}");
            let risen = speed(Vec3::new(-0.5, 0.3, 0.75f64.sqrt())).unwrap();
            let (tan, sin) = ((1.0f64 / 3.0).sqrt(), 0.75f64.sqrt());
            assert!((risen - 16.0 / 3.0 * k).abs() < 1e-12 * k, "{risen}");
            assert!((risen - 4.0 * tan * 4.0 * k / (2.0 * sin)).abs() < 1e-12 * k);
            assert!(speed(Vec3::new(1.0, 0.0, 0.0)).is_none());
        }
    }

    /// A rounded corner: a quarter circle of radius 3 is one of radius 3 (and its copy 8 times as
    /// large, 24), its middle at 45°; an eighth less a little is none, nor is a line.
    #[test]
    fn an_edge_that_turns_like_a_corner_is_a_rounded_corner() {
        let arc = |r: f64, turn: f64| {
            let (s, c) = det::sin_cos(turn);
            let (hs, hc) = det::sin_cos(turn / 2.0);
            let pts = [
                CPoint::new(r, 0.0, 0.0, 1.0),
                CPoint::new(r, r * hs / hc, 0.0, 1.0),
                CPoint::new(r * c, r * s, 0.0, 1.0),
            ];
            let mid = CPoint::new(pts[1].x * hc, pts[1].y * hc, 0.0, hc);
            Curve::new(
                vec![pts[0], mid, pts[2]],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let right = std::f64::consts::FRAC_PI_2;
        for r in [3.0, 24.0] {
            let c = rounded_corner(&arc(r, right)).unwrap().unwrap();
            assert!((c.radius - r).abs() < 1e-8 * r, "{c:?}");
            let h = r * 0.5f64.sqrt();
            assert!((c.at - Vec3::new(h, h, 0.0)).length() < 1e-12 * r, "{c:?}");
        }
        assert_eq!(rounded_corner(&arc(3.0, 0.49 * right)).unwrap(), None);
        let line = vec![
            CPoint::new(0.0, 0.0, 0.0, 1.0),
            CPoint::new(5.0, 1.0, 0.0, 1.0),
        ];
        let line = Curve::new(line, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        assert_eq!(rounded_corner(&line).unwrap(), None);
    }

    /// A fold: the rim's tangents at a right angle, as at a box's corner, but
    /// the loop's vector area along the corner plane, as where a rim crosses a box's crease
    /// straight; with the area square to it (the open box's rim), the same tangents make a
    /// corner of 90°. On a face both edges bound (the plane `z = 0`, its partials `x`, `y`), the
    /// same tangents with an area tilted about 10° out of the corner plane (`x + y/2 + z/5`, a
    /// window's corner on a pipe) are measured about the face's normal: a corner of 90°, not a
    /// fold. The fill's ops tests reach every other answer.
    #[test]
    fn a_vector_area_in_the_corner_plane_is_a_fold() {
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        assert!(matches!(
            rim_turn(x, y, x + y * 0.5, CORNER_BAND_DEG).unwrap(),
            RimTurn::Fold { .. }
        ));
        let tilted = x + y * 0.5 + z * 0.2;
        assert!(matches!(
            rim_turn(x, y, tilted, CORNER_BAND_DEG).unwrap(),
            RimTurn::Fold { .. }
        ));
        assert_eq!(
            rim_turn_on_face(x, y, x, y, tilted, CORNER_BAND_DEG).unwrap(),
            RimTurn::Corner { theta: 90.0 }
        );
        assert_eq!(
            rim_turn(x, y, z, CORNER_BAND_DEG).unwrap(),
            RimTurn::Corner { theta: 90.0 }
        );
    }

    /// A rim over the edge between two faces (module notes, Over an edge of the body). The edge runs
    /// along x, the rim comes to it on the face `z = 0` at the angle `a` to it and leaves on the face
    /// turned down by `d` about it at the angle `b`, the opening towards `+x`. Laid flat, the faces
    /// leave `360° − (180° − a) − (180° − b) = a + b`, whatever `d` is: at 90° each a straight point
    /// whose bisector is the edge itself. With `d = 0` the bisector halves the angle in the one
    /// plane.
    #[test]
    fn a_rim_over_an_edge_turns_by_what_the_faces_leave() {
        let (x, up) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        for d in [0.0f64, 10.0, 90.0, 150.0] {
            let (s, c) = det::sin_cos(d.to_radians());
            // across the edge, down the second face; its normal
            let (down, side) = (Vec3::new(0.0, -c, -s), Vec3::new(0.0, -s, c));
            for (a, b) in [(90.0f64, 90.0f64), (60.0, 50.0), (110.0, 130.0)] {
                let (sa, ca) = det::sin_cos(a.to_radians());
                let (sb, cb) = det::sin_cos(b.to_radians());
                // the rim's directions away from the vertex, `a` and `b` from `+x`
                let back = Vec3::new(ca, sa, 0.0);
                let on = x * cb + down * sb;
                // each face lies on the edge's `−x` side of the rim: its loop runs against the rim
                let faces = [
                    FaceCorner {
                        t_in: x,
                        t_out: back,
                        normal: up,
                    },
                    FaceCorner {
                        t_in: -on,
                        t_out: -x,
                        normal: side,
                    },
                ];
                let turn = unfolded_turn(-back, on, &faces, CORNER_BAND_DEG)
                    .unwrap()
                    .unwrap();
                let theta = match turn {
                    RimTurn::Corner { theta } => {
                        assert!(theta < CORNER_BAND_DEG);
                        theta
                    }
                    RimTurn::Straight { theta } => theta,
                    other => panic!("{other:?}"),
                };
                assert!(
                    (theta - (a + b)).abs() < 1e-12,
                    "{d}°, {a}° + {b}°: {theta}°"
                );
                let half = fold_bisector(-back, on, [up, side]).unwrap();
                if a == 90.0 {
                    assert!((half - x).length() < 1e-14, "{d}°: {half:?}");
                }
                if d == 0.0 {
                    let to = angle_between_deg(half, back);
                    assert!((to - 0.5 * (a + b)).abs() < 1e-12, "{to}°");
                }
            }
        }
        assert!(fold_bisector(x, up, [up, -up]).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
