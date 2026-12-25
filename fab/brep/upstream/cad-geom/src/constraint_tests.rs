
    use super::*;

    #[test]
    fn rigid_anchors_take_as_many_points_as_the_shape_spans() {
        let line = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [4.0, 0.0, 0.0]];
        assert_eq!(rigid_anchors(&line, 1e-9), vec![0, 2]);
        let flat = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [2.0, 1.0, 0.0],
        ];
        assert_eq!(rigid_anchors(&flat, 1e-9), vec![0, 1, 2]);
        // The farthest from the origin is (4, 0, 0), which gives the X axis. Off that axis (1, 1, 3)
        // is sqrt(10) away and (1, 2, 0) only 2, so it comes third; the plane through the three
        // is normal to (0, -3, 1), and (1, 2, 0) lies 6 off it, so it comes last.
        let solid = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [1.0, 1.0, 3.0],
        ];
        assert_eq!(rigid_anchors(&solid, 1e-9), vec![0, 1, 3, 2]);
        assert_eq!(rigid_anchors(&[[1.0, 1.0, 1.0]; 3], 1e-9), vec![0]);
        assert!(rigid_anchors(&[], 1e-9).is_empty());
    }

    #[test]
    fn one_translation_needs_the_same_shift_for_every_point() {
        let moved = [
            ([0.0, 0.0, 0.0], [3.0, 4.0, 2.0]),
            ([0.0, 10.0, 0.0], [3.0, 14.0, 2.0]),
        ];
        assert!(one_translation(&moved, 1e-9));
        let turned = [
            ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, 10.0, 0.0], [-10.0, 0.0, 0.0]),
        ];
        assert!(!one_translation(&turned, 1e-9));
        assert!(one_translation(&[], 1e-9));
    }

    #[test]
    fn target_progress_accepts_partial_motion_but_rejects_stationary_or_worse_poses() {
        let before = V::<f64>::of([0.0, 0.0, 0.0]);
        let target = V::<f64>::of([3.0, 4.0, 0.0]);
        // Holding X still permits the Y target: squared error falls from 25 to 9.
        let partial = V::<f64>::of([0.0, 4.0, 0.0]);
        assert!(target_progress([(before, partial, target)], 1e-6));
        assert!(!target_progress([(before, before, target)], 1e-6));
        // Motion alone is insufficient: moving away increases squared error to 100.
        let away = V::<f64>::of([-3.0, -4.0, 0.0]);
        assert!(!target_progress([(before, away, target)], 1e-6));
        // Reaching an already-nearby target below the positional tolerance is noise.
        let nearby = V::<f64>::of([1e-8, 0.0, 0.0]);
        assert!(!target_progress([(before, nearby, nearby)], 1e-6));
        assert!(!target_progress([], 1e-6));
    }

    #[test]
    fn arc_midpoint_vanishes_on_chord_bisector_and_gives_signed_offset() {
        let s = V::<f64>::of([0.0, 0.0, 0.0]);
        let e = V::<f64>::of([6.0, 8.0, 0.0]);
        let m_mid = V::<f64>::of([3.0 - 4.0, 4.0 + 3.0, 2.5]);
        assert!(arc_midpoint(s, m_mid, e).abs() < 1e-12);

        let dir = unit(e - s);
        let m_plus = m_mid + dir.scale(1.75);
        assert!((arc_midpoint(s, m_plus, e) - 1.75).abs() < 1e-12);
        let m_minus = m_mid - dir.scale(2.25);
        assert!((arc_midpoint(s, m_minus, e) + 2.25).abs() < 1e-12);
    }

    #[test]
    fn arc_midpoint_dual_derivatives_match_central_differences() {
        let pts = [[1.2, -0.7, 3.4], [2.8, 1.9, -0.5], [5.1, 2.3, 4.6]];
        let v_dual = |k: usize| {
            let p = pts[k];
            V {
                x: Dual::var(p[0], 3 * k),
                y: Dual::var(p[1], 3 * k + 1),
                z: Dual::var(p[2], 3 * k + 2),
            }
        };
        let dual = arc_midpoint(v_dual(0), v_dual(1), v_dual(2));
        let plain = arc_midpoint(
            V::<f64>::of(pts[0]),
            V::<f64>::of(pts[1]),
            V::<f64>::of(pts[2]),
        );
        assert!((dual.v - plain).abs() < 1e-12);

        let h = 1e-7;
        for k in 0..3 {
            for axis in 0..3 {
                let mut plus = pts;
                let mut minus = pts;
                plus[k][axis] += h;
                minus[k][axis] -= h;
                let fd = (arc_midpoint(
                    V::<f64>::of(plus[0]),
                    V::<f64>::of(plus[1]),
                    V::<f64>::of(plus[2]),
                ) - arc_midpoint(
                    V::<f64>::of(minus[0]),
                    V::<f64>::of(minus[1]),
                    V::<f64>::of(minus[2]),
                )) / (2.0 * h);
                assert!(
                    (dual.d[3 * k + axis] - fd).abs() < 1e-8,
                    "k={k} axis={axis}: {} vs {fd}",
                    dual.d[3 * k + axis]
                );
            }
        }
    }

    #[test]
    fn corner_round_fit_and_distinct_points_enforce_leg_and_distance_bounds() {
        let corner = V::<f64>::of([0.0, 0.0, 0.0]);
        let far_a = V::<f64>::of([10.0, 0.0, 0.0]);
        let far_b = V::<f64>::of([0.0, 10.0, 0.0]);
        let (arc, setback) = corner_round_fit(corner, far_a, far_b, 3.0).expect("fits");
        assert!((setback - 3.0).abs() < 1e-12);
        assert!((arc[0][0] - 3.0).abs() < 1e-12 && (arc[2][1] - 3.0).abs() < 1e-12);

        // Setback equal to or larger than a leg is rejected as OutOfRange.
        assert_eq!(
            corner_round_fit(corner, far_a, far_b, 10.0),
            Err(NoCorner::OutOfRange)
        );
        assert_eq!(
            corner_round_fit(corner, far_a, far_b, 12.0),
            Err(NoCorner::OutOfRange)
        );

        assert!(distinct_points(corner, V::of([0.0, 0.0, 1e-5]), 1e-6));
        assert!(!distinct_points(corner, V::of([0.0, 0.0, 1e-7]), 1e-6));
        assert!(!distinct_points(corner, V::of([f64::NAN, 0.0, 0.0]), 1e-6));
    }

    fn check_jacobian_with_scales<const M: usize, const P: usize>(
        pts: [[f64; 3]; P],
        scale: impl Fn(&[V<f64>]) -> [f64; M],
        f_plain: impl Fn(&[V<f64>]) -> [f64; M],
        f_dual: impl Fn(&[V<Dual>]) -> [Dual; M],
    ) {
        let v_dual: Vec<V<Dual>> = (0..P)
            .map(|k| V {
                x: Dual::var(pts[k][0], 3 * k),
                y: Dual::var(pts[k][1], 3 * k + 1),
                z: Dual::var(pts[k][2], 3 * k + 2),
            })
            .collect();
        let v_plain: Vec<V<f64>> = pts.iter().copied().map(V::of).collect();
        let base_scale = scale(&v_plain);
        let duals = f_dual(&v_dual);
        let plains = f_plain(&v_plain);
        for (d, p) in duals.iter().zip(plains.iter()) {
            assert!((d.v - p).abs() < 1e-12, "value mismatch: {} vs {p}", d.v);
        }
        let h = 1e-7;
        for k in 0..P {
            for axis in 0..3 {
                let mut plus = pts;
                let mut minus = pts;
                plus[k][axis] += h;
                minus[k][axis] -= h;
                let vp: Vec<V<f64>> = plus.iter().copied().map(V::of).collect();
                let vm: Vec<V<f64>> = minus.iter().copied().map(V::of).collect();
                let sp = scale(&vp);
                let sm = scale(&vm);
                let rp = f_plain(&vp);
                let rm = f_plain(&vm);
                for i in 0..M {
                    let vp_frozen = rp[i] * (base_scale[i] / sp[i]);
                    let vm_frozen = rm[i] * (base_scale[i] / sm[i]);
                    let fd = (vp_frozen - vm_frozen) / (2.0 * h);
                    assert!(
                        (duals[i].d[3 * k + axis] - fd).abs() < 1e-6,
                        "row={i} k={k} axis={axis}: {} vs {fd}",
                        duals[i].d[3 * k + axis]
                    );
                }
            }
        }
    }

    #[test]
    fn perpendicular_to_plane_and_tangent_residuals_and_jacobians() {
        // 1. perpendicular_to_plane: vanishes along normal, matches FD off it.
        let n = V::<f64>::of([0.0, 0.0, 1.0]);
        let r = perpendicular_to_plane(V::of([1.0, 2.0, 0.0]), V::of([1.0, 2.0, 7.0]), n);
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [[1.0, -2.0, 0.5], [2.5, 1.3, 4.2]],
            |p| [(p[1] - p[0]).len(); 3],
            |p| perpendicular_to_plane(p[0], p[1], V::of([0.0, 0.0, 1.0])),
            |p| perpendicular_to_plane(p[0], p[1], V::of([0.0, 0.0, 1.0])),
        );

        // 2. line_tangent_to_circle: line y = 5 tangent to circle radius 5 at origin in XY.
        let r = line_tangent_to_circle(
            V::<f64>::of([-4.0, 5.0, 0.0]),
            V::of([8.0, 5.0, 0.0]),
            V::of([5.0, 0.0, 0.0]),
            V::of([0.0, 5.0, 0.0]),
            V::of([-5.0, 0.0, 0.0]),
        );
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [
                [-3.0, 6.2, 0.4],
                [7.1, 4.8, -0.3],
                [5.1, 0.2, 0.1],
                [-0.2, 4.9, -0.2],
                [-5.0, -0.1, 0.3],
            ],
            |_| [1.0; 3],
            |p| line_tangent_to_circle(p[0], p[1], p[2], p[3], p[4]),
            |p| line_tangent_to_circle(p[0], p[1], p[2], p[3], p[4]),
        );

        // 3. line_end_tangent_to_circle: end at (0, 5, 0), line along +X.
        let r = line_end_tangent_to_circle(
            V::<f64>::of([0.0, 5.0, 0.0]),
            V::of([6.0, 5.0, 0.0]),
            V::of([5.0, 0.0, 0.0]),
            V::of([0.0, 5.0, 0.0]),
            V::of([-5.0, 0.0, 0.0]),
        );
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [
                [0.4, 5.2, 0.3],
                [6.1, 4.7, -0.5],
                [5.0, 0.1, -0.1],
                [-0.1, 5.0, 0.2],
                [-5.1, 0.0, 0.1],
            ],
            |p| {
                let w = (p[1] - p[0]).len();
                [1.0, 1.0, w, w]
            },
            |p| line_end_tangent_to_circle(p[0], p[1], p[2], p[3], p[4]),
            |p| line_end_tangent_to_circle(p[0], p[1], p[2], p[3], p[4]),
        );

        // 4. direction_tangent_to_line
        let r = direction_tangent_to_line(
            V::<f64>::of([4.0, 0.0, 0.0]),
            V::of([8.0, 0.0, 0.0]),
            V::of([0.0, 0.0, 0.0]),
            V::of([10.0, 0.0, 0.0]),
        );
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [
                [4.1, 0.3, -0.2],
                [7.8, 0.9, 0.5],
                [0.1, -0.2, 0.1],
                [10.2, 0.4, -0.3],
            ],
            |p| {
                let w = (p[1] - p[0]).len();
                [1.0, 1.0, 1.0, w, w, w]
            },
            |p| direction_tangent_to_line(p[0], p[1], p[2], p[3]),
            |p| direction_tangent_to_line(p[0], p[1], p[2], p[3]),
        );

        // 5. arc_end_tangent_to_line: semicircle from (0,0,0) through (5,5,0) to (10,0,0)
        //    tangent to line along Y at start (0,0,0).
        let r = arc_end_tangent_to_line(
            V::<f64>::of([0.0, 0.0, 0.0]),
            V::of([5.0, 5.0, 0.0]),
            V::of([10.0, 0.0, 0.0]),
            0,
            V::of([0.0, -5.0, 0.0]),
            V::of([0.0, 5.0, 0.0]),
        );
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [
                [0.2, 0.1, 0.3],
                [5.1, 4.9, -0.2],
                [9.8, 0.3, 0.4],
                [0.1, -4.8, -0.1],
                [-0.2, 5.2, 0.2],
            ],
            |p| {
                let w = (p[2] - p[0]).len();
                [1.0, 1.0, 1.0, w, w, w]
            },
            |p| arc_end_tangent_to_line(p[0], p[1], p[2], 0, p[3], p[4]),
            |p| arc_end_tangent_to_line(p[0], p[1], p[2], 0, p[3], p[4]),
        );

        // 6. arc_end_tangent_to_circle: arc ending at (5, 0, 0) vertical in XZ, tangent to
        //    horizontal circle in XY through (5,0,0), (0,5,0), (-5,0,0).
        let r = arc_end_tangent_to_circle(
            V::<f64>::of([5.0, 0.0, 0.0]),
            V::of([10.0, 5.0, 0.0]),
            V::of([15.0, 0.0, 0.0]),
            0,
            V::of([5.0, 0.0, 0.0]),
            V::of([0.0, 5.0, 0.0]),
            V::of([-5.0, 0.0, 0.0]),
        );
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [
                [5.2, 0.1, 0.3],
                [10.1, 4.8, -0.4],
                [14.9, -0.2, 0.2],
                [5.1, -0.2, 0.1],
                [0.2, 5.1, -0.2],
                [-4.9, 0.3, 0.1],
            ],
            |p| {
                let w = (p[2] - p[0]).len();
                [1.0, 1.0, w, w, w]
            },
            |p| arc_end_tangent_to_circle(p[0], p[1], p[2], 0, p[3], p[4], p[5]),
            |p| arc_end_tangent_to_circle(p[0], p[1], p[2], 0, p[3], p[4], p[5]),
        );

        // 7. tangent_to_plane variants
        let o = V::of([0.0, 0.0, 3.0]);
        let r = line_tangent_to_plane(V::of([1.0, 2.0, 3.0]), V::of([4.0, 5.0, 3.0]), o, n);
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        let r = direction_tangent_to_plane(V::of([1.0, 2.0, 3.0]), V::of([4.0, 5.0, 3.0]), o, n);
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        let r = arc_end_tangent_to_plane(
            V::of([0.0, 0.0, 3.0]),
            V::of([5.0, 0.0, 8.0]),
            V::of([10.0, 0.0, 3.0]),
            0,
            o,
            V::of([1.0, 0.0, 0.0]),
        );
        assert!(r.iter().all(|v| v.abs() < 1e-12));
        check_jacobian_with_scales(
            [[0.1, 0.2, 3.3], [5.2, -0.1, 7.8], [10.1, 0.3, 3.1]],
            |p| [1.0, (p[2] - p[0]).len()],
            |p| {
                arc_end_tangent_to_plane(
                    p[0],
                    p[1],
                    p[2],
                    0,
                    V::of([0.0, 0.0, 3.0]),
                    V::of([1.0, 0.0, 0.0]),
                )
            },
            |p| {
                arc_end_tangent_to_plane(
                    p[0],
                    p[1],
                    p[2],
                    0,
                    V::of([0.0, 0.0, 3.0]),
                    V::of([1.0, 0.0, 0.0]),
                )
            },
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
