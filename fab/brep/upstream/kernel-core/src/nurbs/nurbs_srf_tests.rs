
    use super::*;
    use crate::nurbs::math::NOW;

    fn grid(n: usize, m: usize, f: impl Fn(usize, usize) -> [f64; 3]) -> Net {
        (0..=n)
            .map(|i| {
                (0..=m)
                    .map(|j| {
                        let [x, y, z] = f(i, j);
                        CPoint::new(x, y, z, NOW)
                    })
                    .collect()
            })
            .collect()
    }

    fn clamped(cnt: usize, p: usize, interior: &[f64]) -> Vec<f64> {
        let mut k = vec![0.0; p + 1];
        k.extend_from_slice(interior);
        k.extend(vec![1.0; p + 1]);
        assert_eq!(k.len(), cnt);
        k
    }

    fn bicubic() -> Surface {
        let net = grid(4, 3, |i, j| {
            [i as f64, j as f64, ((i * j) % 3) as f64 * 0.5]
        });
        Surface::new(net, 3, 2, clamped(9, 3, &[0.4]), clamped(7, 2, &[0.5])).unwrap()
    }

    #[test]
    fn plane_has_zero_chord_heights() {
        let net = grid(3, 3, |i, j| [i as f64, j as f64, 0.0]);
        let s = Surface::new(net, 3, 3, clamped(8, 3, &[]), clamped(8, 3, &[])).unwrap();
        let c = compute_net_constants(None, &s, 1e-9, ConstantsRequest::ALL).unwrap();
        assert_eq!(c.u_chord_height, Some(0.0));
        assert_eq!(c.v_chord_height, Some(0.0));
        assert_eq!(c.uv_chord_height, Some(0.0));
        assert_eq!(c.u_angle_deg, Some(0.0));
        assert_eq!(c.v_angle_deg, Some(0.0));
    }

    #[test]
    fn request_selects_outputs() {
        let s = bicubic();
        let req = ConstantsRequest {
            u_chord_height: false,
            v_chord_height: true,
            u_angle_deg: true,
            v_angle_deg: false,
            uv_chord_height: false,
        };
        let c = compute_net_constants(None, &s, 1e-9, req).unwrap();
        assert!(c.u_chord_height.is_none());
        assert!(c.v_chord_height.is_some());
        assert!(c.u_angle_deg.is_some());
        assert!(c.v_angle_deg.is_none());
        assert!(c.uv_chord_height.is_none());
    }

    #[test]
    fn surf_constants_of_a_plane() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 2.0, 3.0);
        let mut f = |uv: Point2| -> Result<Point3> { Ok(Vec3::new(uv.x, uv.y, 0.0)) };
        let c = compute_surf_constants(&mut f, &dom, ConstantsRequest::ALL).unwrap();
        assert_eq!(c.u_chord_height, Some(0.0));
        assert_eq!(c.uv_chord_height, Some(0.0));
        assert_eq!(c.u_angle_deg, Some(0.0));
        assert!(!c.nonfinite_angle_length);
    }

    #[test]
    fn angle_length_diagnostic_uses_differences_not_positions() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let angles = ConstantsRequest {
            u_chord_height: false,
            v_chord_height: false,
            uv_chord_height: false,
            ..ConstantsRequest::ALL
        };
        for x in [0.0, 1e155] {
            let mut eval = |uv: Point2| Ok(Vec3::new(x, uv.x, uv.y));
            let c = compute_surf_constants(&mut eval, &dom, angles).unwrap();
            assert!(!c.nonfinite_angle_length, "translation {x}");
            assert_eq!((c.u_angle_deg, c.v_angle_deg), (Some(0.0), Some(0.0)));
        }

        let mut eval = |uv: Point2| Ok(Vec3::new(uv.x * 1e300, uv.y, 0.0));
        let c = compute_surf_constants(&mut eval, &dom, angles).unwrap();
        assert!(c.nonfinite_angle_length);
        // Preserve the original computed outputs, even though division by infinity
        // turns the u-direction into zero and reports spurious 90-degree turns.
        assert_eq!((c.u_angle_deg, c.v_angle_deg), (Some(270.0), Some(0.0)));

        let no_angles = ConstantsRequest {
            u_angle_deg: false,
            v_angle_deg: false,
            ..angles
        };
        let c = compute_surf_constants(&mut eval, &dom, no_angles).unwrap();
        assert!(
            !c.nonfinite_angle_length,
            "unrequested measurements must not run"
        );
    }

    #[test]
    fn net_constants_delegate_to_surface() {
        let s = bicubic();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut f = |uv: Point2| s.eval(uv.x, uv.y, Side::Left, Side::Left);
        let a = compute_net_constants(
            Some((&mut f as &mut PointEvaluator<'_>, &dom)),
            &s,
            1e-9,
            ConstantsRequest::ALL,
        )
        .unwrap();
        let mut g = |uv: Point2| s.eval(uv.x, uv.y, Side::Left, Side::Left);
        let b = compute_surf_constants(&mut g, &dom, ConstantsRequest::ALL).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn decompose_matches_nlib() {
        let s = bicubic();
        let a = decompose_srf(&s).unwrap();
        let b = srf_tool::decompose_to_bez(&s).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a.first().unwrap().len(), 2);
        for (ra, rb) in a.iter().zip(&b) {
            for (pa, pb) in ra.iter().zip(rb) {
                assert_eq!(pa.cpts(), pb.cpts());
                assert_eq!(pa.u_knots(), pb.u_knots());
                assert_eq!(pa.v_knots(), pb.v_knots());
            }
        }
    }

    #[test]
    fn split_checks() {
        let s = bicubic();
        assert!(split_srf(&s, 0.0, Direction::U).is_err());
        assert!(split_srf(&s, 0.5, Direction::UV).is_err());
        let (l, r) = split_srf(&s, 0.3, Direction::V).unwrap();
        assert_eq!(l.v_knots().last(), Some(&0.3));
        assert_eq!(r.v_knots().first(), Some(&0.3));
    }

    #[test]
    fn alloc_copy_degenerate() {
        let z = allocate_nurb_surface(2, 3, 1, 2, 4, 6).unwrap();
        assert_eq!(z.array_sizes(), (2, 3, 4, 6));
        assert!(is_nsrf_degenerate(&z, EFF_ZERO).unwrap());
        let s = bicubic();
        assert_eq!(copy_nurb_surface(&s), s);
        assert!(!is_nsrf_degenerate(&s, EFF_ZERO).unwrap());
        assert!(is_nsrf_degenerate(&s, 100.0).unwrap());
    }

    #[test]
    fn allocate_absurd_surface_is_an_error() {
        // fuzz regressions (nurbs.nurbs_srf fuzz00748, fuzz01665): absurd sizes
        // aborted the allocation
        // (sizes beyond the 47-bit address space, so no test machine can grant them)
        assert!(allocate_nurb_surface(1 << 46, 1, 1, 1, 3, 3).is_err());
        assert!(allocate_nurb_surface(1 << 62, 1 << 62, 1, 1, 3, 3).is_err());
        assert!(allocate_nurb_surface(1, 1, 1, 1, 1 << 47, 3).is_err());
        assert!(allocate_nurb_surface(1, 1, 1, 1, 3, 3).is_ok());
    }

    #[test]
    fn alloc_zero_fills_small_surface() {
        let s = allocate_nurb_surface(1, 1, 1, 1, 3, 3).unwrap();
        assert_eq!(s.array_sizes(), (1, 1, 3, 3));
        assert!(s.cpts().iter().flatten().all(|c| *c == CPoint::ZERO));
        assert!(s.u_knots().iter().all(|k| *k == 0.0));
        assert!(s.v_knots().iter().all(|k| *k == 0.0));
    }

    #[test]
    fn storage_bytes_counts_headers_and_payload() {
        let (rows, cols, u_len, v_len) = (2, 3, 4, 5);
        let payload = rows * cols * size_of::<CPoint>() + (u_len + v_len) * size_of::<f64>();
        let expected = rows * size_of::<Vec<CPoint>>() + payload;
        assert_eq!(storage_bytes(rows, cols, u_len, v_len), Some(expected));
        // The row headers are not in the point and knot payload alone.
        assert!(expected > payload);
    }

    #[test]
    fn storage_boundary_uses_one_surface_budget() {
        let fixed = size_of::<Vec<CPoint>>() + 2 * size_of::<f64>();
        let cols = (limits::MAX_ALLOC_BYTES - fixed) / size_of::<CPoint>();
        let at_cap = storage_bytes(1, cols, 1, 1).unwrap();
        assert!(at_cap <= limits::MAX_ALLOC_BYTES);
        assert!(limits::fits::<u8>(at_cap));
        let over = storage_bytes(1, cols + 1, 1, 1).unwrap();
        assert!(over > limits::MAX_ALLOC_BYTES);
        assert!(!limits::fits::<u8>(over));
    }

    #[test]
    fn tall_narrow_net_headers_count() {
        let knots = 2 * size_of::<f64>();
        let per_row = size_of::<CPoint>() + size_of::<Vec<CPoint>>();
        let rows = (limits::MAX_ALLOC_BYTES - knots) / per_row + 1;
        let total = storage_bytes(rows, 1, 1, 1).unwrap();
        assert!(total > limits::MAX_ALLOC_BYTES);
        // Without the row headers this tall net would look affordable.
        assert!(rows * size_of::<CPoint>() + knots <= limits::MAX_ALLOC_BYTES);
    }

    #[test]
    fn storage_bytes_overflow_is_none() {
        assert_eq!(storage_bytes(usize::MAX, 1, 1, 1), None); // row headers
        assert_eq!(storage_bytes(1, usize::MAX, 1, 1), None); // point product
        assert_eq!(storage_bytes(1, 1, usize::MAX, 1), None); // knot sum
    }

    #[test]
    fn allocate_over_cap_is_refused_before_allocation() {
        let fixed = size_of::<Vec<CPoint>>() + 2 * size_of::<f64>();
        let cols = (limits::MAX_ALLOC_BYTES - fixed) / size_of::<CPoint>();
        // One column past the largest one-row surface that fits the logical budget.
        let err = allocate_nurb_surface(0, cols, 1, 1, 0, 0).unwrap_err();
        assert!(matches!(
            err,
            SolidError::InvalidInput {
                operation: OP_ALLOC,
                reason: "storage too large for memory",
            }
        ));
    }

    #[test]
    fn allocate_overflow_is_index_too_large() {
        let point_overflow = usize::MAX / 2 + 1;
        for (n, m, r, s) in [
            (usize::MAX, 1, 0, 0),
            (0, point_overflow, 0, 0),
            (0, 0, usize::MAX - 1, usize::MAX - 1),
        ] {
            let err = allocate_nurb_surface(n, m, 1, 1, r, s).unwrap_err();
            assert!(matches!(
                err,
                SolidError::InvalidInput {
                    operation: OP_ALLOC,
                    reason: "index too large",
                }
            ));
        }
    }

    /// A rational biquadratic Bezier patch (a bulging sheet) with the given weight on
    /// every control point but the middle one, which gets `centre`.
    fn rational_patch(corner: f64, centre: f64) -> Surface {
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let w = if (i, j) == (1, 1) { centre } else { corner };
                        let z = if (i, j) == (1, 1) { 2.0 } else { 0.0 };
                        CPoint::weighted(Vec3::new(f64::from(i), f64::from(j) * 1.5, z), w)
                    })
                    .collect()
            })
            .collect();
        let k = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        Surface::new(net, 2, 2, k.clone(), k).unwrap()
    }

    fn surface_samples(s: &Surface, u: (f64, f64), v: (f64, f64)) -> Vec<Vec3> {
        let mut out = Vec::new();
        for a in 0..=12 {
            for b in 0..=12 {
                let uu = u.0 + (u.1 - u.0) * f64::from(a) / 12.0;
                let vv = v.0 + (v.1 - v.0) * f64::from(b) / 12.0;
                out.push(s.eval(uu, vv, Side::Left, Side::Left).unwrap());
            }
        }
        out
    }

    #[test]
    fn a_piece_box_holds_its_rectangle_s_samples_and_shrinks_with_it() {
        for s in [bicubic(), rational_patch(1.0, 3.0)] {
            let (u0, u1) = (s.u_knots()[0], *s.u_knots().last().unwrap());
            let (v0, v1) = (s.v_knots()[0], *s.v_knots().last().unwrap());
            // The whole domain: the control net's box, grown by the rounding allowance.
            let whole = srf_piece_box(&s, (u0, u1), (v0, v1)).unwrap();
            let net = points_box(s.rows().flatten().map(|&c| hull_point(c).unwrap())).unwrap();
            assert!(net.is_contained_by(&whole, 0.0));
            assert!(whole.is_contained_by(&net, 1e-12));
            // Rectangles inside one span, across the knots, and on the domain's sides.
            for (u, v) in [
                ((0.1, 0.3), (0.1, 0.4)),
                ((0.3, 0.7), (0.2, 0.9)),
                ((0.4, 0.5), (0.5, 0.75)),
                ((u0, 0.2), (0.6, v1)),
                ((0.9, u1), (v0, 0.05)),
            ] {
                let bx = srf_piece_box(&s, u, v).unwrap();
                for p in surface_samples(&s, u, v) {
                    assert!(bx.contains_point(p, 1e-13), "u={u:?} v={v:?} p={p:?}");
                }
                assert!(bx.is_contained_by(&whole, 1e-12), "u={u:?} v={v:?}");
            }
            // Halving a rectangle about a point shrinks its box towards the point.
            let (cu, cv) = (0.45, 0.55);
            let centre = s.eval(cu, cv, Side::Left, Side::Left).unwrap();
            let mut half = 0.25;
            let mut last = f64::INFINITY;
            for _ in 0..20 {
                let bx = srf_piece_box(&s, (cu - half, cu + half), (cv - half, cv + half)).unwrap();
                assert!(bx.contains_point(centre, 1e-13), "half={half}");
                let size = bx.size().length();
                assert!(size < 0.75 * last, "half={half}: {size} after {last}");
                last = size;
                half *= 0.5;
            }
            assert!(last < 1e-4, "{last}");
        }
    }

    #[test]
    fn a_rectangle_that_is_empty_or_outside_the_domain_has_no_piece_box() {
        let s = bicubic();
        for (u, v) in [
            ((0.2, 0.2), (0.1, 0.4)),
            ((0.6, 0.3), (0.1, 0.4)),
            ((0.1, 0.4), (0.5, 0.5)),
            ((-1e-9, 0.4), (0.1, 0.4)),
            ((0.1, 1.0 + 1e-9), (0.1, 0.4)),
            ((0.1, 0.4), (0.1, f64::NAN)),
            ((f64::NEG_INFINITY, 0.4), (0.1, 0.4)),
        ] {
            assert!(srf_piece_box(&s, u, v).is_none(), "u={u:?} v={v:?}");
        }
        for w in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let r = rational_patch(1.0, w);
            assert!(srf_piece_box(&r, (0.1, 0.4), (0.1, 0.4)).is_none(), "w={w}");
        }
        // Knots that are not clamped: no Bezier pieces to split.
        let mut open = bicubic();
        open.u_knots_mut()[0] = -0.5;
        assert!(srf_piece_box(&open, (0.1, 0.4), (0.1, 0.4)).is_none());
    }

    #[test]
    fn a_band_inside_one_span_is_the_surface_there_as_a_bezier_across_it() {
        for s in [bicubic(), rational_patch(1.0, 3.0)] {
            let (u0, u1) = (s.u_knots()[0], *s.u_knots().last().unwrap());
            let (v0, v1) = (s.v_knots()[0], *s.v_knots().last().unwrap());
            for (dir, (a, b)) in [
                (Direction::U, (0.0, 0.2)),
                (Direction::U, (0.1, 0.3)),
                (Direction::U, (0.75, 1.0)),
                (Direction::V, (0.0, 0.25)),
                (Direction::V, (0.6, 0.9)),
                (Direction::V, (0.8, 1.0)),
            ] {
                let band = srf_band_bezier(&s, a, b, dir).unwrap();
                let (deg, knots) = match dir {
                    Direction::U => (band.p(), band.u_knots()),
                    _ => (band.q(), band.v_knots()),
                };
                assert_eq!(knots.len(), 2 * deg + 2, "{dir:?} {a} {b}");
                assert!(knots[..=deg].iter().all(|&t| t == a), "{dir:?} {a} {b}");
                assert!(knots[deg + 1..].iter().all(|&t| t == b), "{dir:?} {a} {b}");
                let (u, v) = match dir {
                    Direction::U => ((a, b), (v0, v1)),
                    _ => ((u0, u1), (a, b)),
                };
                let ours = surface_samples(&band, u, v);
                for (x, y) in surface_samples(&s, u, v).into_iter().zip(ours) {
                    assert!((x - y).length() < 1e-13, "{dir:?} {a} {b}: {x:?} {y:?}");
                }
            }
        }
        // Across a knot, empty, not finite, or both directions: no band.
        let s = bicubic();
        for (dir, a, b) in [
            (Direction::U, 0.3, 0.5),
            (Direction::V, 0.4, 0.6),
            (Direction::U, 0.2, 0.2),
            (Direction::U, 0.3, 0.2),
            (Direction::V, f64::NAN, 0.2),
            (Direction::U, -0.1, 0.2),
            (Direction::UV, 0.1, 0.2),
        ] {
            assert!(srf_band_bezier(&s, a, b, dir).is_none(), "{dir:?} {a} {b}");
        }
    }

    /// #28777 (review): a knot span whose width or whose ratio to the band's offset overflows
    /// gives no band, not control points of NaN.
    #[test]
    fn a_band_over_a_span_of_overflowing_width_is_none() {
        let net = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::weighted(Vec3::new(f64::from(i), f64::from(j), 0.0), 1.0))
                    .collect()
            })
            .collect();
        let big = 1e308;
        let s = Surface::new(
            net,
            1,
            1,
            vec![-big, -big, big, big],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(srf_band_bezier(&s, 0.0, big, Direction::U).is_none());
        assert!(srf_band_bezier(&s, 0.0, 0.5, Direction::V).is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
