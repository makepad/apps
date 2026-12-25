
    use super::*;

    /// Parts worked out ahead ([`LiftAhead`]) are taken as the lift would work each out
    /// itself, bit for bit, in the lift's own order, while halves are pushed as it goes; on a
    /// kernel that does not decline, parts are worked out on other threads too.
    #[test]
    fn lift_parts_worked_out_ahead_are_the_parts_one_by_one() {
        use std::collections::HashSet;
        use std::sync::Mutex;
        let threads = Mutex::new(HashSet::new());
        let eval = |a: f64, b: f64| -> Result<LiftPart> {
            threads.lock().unwrap().insert(std::thread::current().id());
            // (long enough that the workers take parts)
            std::thread::sleep(std::time::Duration::from_micros(200));
            if a.to_bits() == 0.5_f64.to_bits() {
                return Err(lift_too_far());
            }
            Ok(LiftPart {
                bound: ((a * 7.3 + b * 13.1) * 64.0).fract(),
                at_middle: b - a,
            })
        };
        let run = |k: &Kernel| {
            let mut todo: Vec<(f64, f64, usize)> = (0..64)
                .rev()
                .map(|i| (f64::from(i) / 64.0, f64::from(i + 1) / 64.0, 0))
                .collect();
            let mut ahead = LiftAhead::new(k);
            let mut taken = Vec::new();
            while let Some((a, b, depth)) = todo.pop() {
                let part = ahead.take(a, b, &todo, &eval);
                let want = eval(a, b);
                match (&part, &want) {
                    (Ok(p), Ok(w)) => {
                        assert_eq!(p.bound.to_bits(), w.bound.to_bits(), "[{a}, {b}]");
                        assert_eq!(p.at_middle.to_bits(), w.at_middle.to_bits(), "[{a}, {b}]");
                    }
                    (Err(p), Err(w)) => assert_eq!(format!("{p:?}"), format!("{w:?}")),
                    _ => panic!("[{a}, {b}]: {} vs {}", part.is_ok(), want.is_ok()),
                }
                taken.push((a.to_bits(), b.to_bits(), part.is_ok()));
                if depth < 3 && part.as_ref().is_ok_and(|p| p.bound > 0.3) {
                    let m = 0.5 * (a + b);
                    todo.push((m, b, depth + 1));
                    todo.push((a, m, depth + 1));
                }
            }
            taken
        };
        let mut alone = Kernel::default();
        alone.set_cancel_token(crate::kernel::CancelToken::after_polls(u64::MAX));
        assert!(crate::beside::declines(&alone));
        let one_by_one = run(&alone);
        assert!(one_by_one.len() > 64, "{} parts", one_by_one.len());
        let k = Kernel::default();
        if crate::beside::declines(&k) {
            return;
        }
        // (again while other tests' calls hold the workers or every helper thread of the
        // process, which leaves a lift's parts one by one)
        let mut seen = 0;
        for _ in 0..1000 {
            threads.lock().unwrap().clear();
            let worked_ahead = run(&k);
            assert_eq!(worked_ahead, one_by_one);
            seen = threads.lock().unwrap().len();
            if seen > 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(seen > 1, "parts worked out on {seen} thread(s)");
    }

    /// A lift of many parts (a UV curve of 48 spans on a curved net) gives the same bound
    /// with its parts worked out ahead as one by one, and the same refusal.
    #[test]
    fn a_lift_of_many_parts_is_the_same_worked_out_ahead() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let spans = 48_u32;
        let srf = NlSurface::new(
            vec![
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 0.0, NOW),
                ],
                vec![
                    CPoint::new(0.5, 0.0, 0.0, NOW),
                    CPoint::new(0.5, 1.0, 0.0, NOW),
                ],
                vec![
                    CPoint::new(1.0, 0.0, 0.5, NOW),
                    CPoint::new(1.0, 1.0, 0.5, NOW),
                ],
            ],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(srf, false));
        // (a degree-1 UV curve along u = v = t at 49 points, and the 3D curve through the
        // surface's points there, bowed off it by up to `bow`)
        let knots = |n: u32| -> Vec<f64> {
            let mut kv = vec![0.0, 0.0];
            kv.extend((1..n).map(|i| f64::from(i) / f64::from(n)));
            kv.extend([1.0, 1.0]);
            kv
        };
        let uv_pts: Vec<CPoint> = (0..=spans)
            .map(|i| {
                let t = f64::from(i) / f64::from(spans);
                CPoint::new(t, t, NOZ, NOW)
            })
            .collect();
        let uv = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(uv_pts, 1, knots(spans)).unwrap(),
            2,
            false,
        ));
        let lifted = |bow: f64| -> Curve {
            let pts: Vec<CPoint> = (0..=spans)
                .map(|i| {
                    let t = f64::from(i) / f64::from(spans);
                    let lift = if i % 2 == 1 { bow } else { 0.0 };
                    CPoint::new(t, t, 0.5 * t * t + lift, NOW)
                })
                .collect();
            Curve::from(BSplineCurve::from_nurb(
                NlCurve::new(pts, 1, knots(spans)).unwrap(),
                3,
                false,
            ))
        };
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let tol = 1e-3;
        let mut alone = Kernel::default();
        alone.set_cancel_token(crate::kernel::CancelToken::after_polls(u64::MAX));
        let k = Kernel::default();
        for bow in [1e-4, 5e-4, 2e-3] {
            let c3 = lifted(bow);
            let one_by_one = certified_lift(&alone, &surface, &uv, &c3, ivl, tol);
            let worked_ahead = certified_lift(&k, &surface, &uv, &c3, ivl, tol);
            match (&one_by_one, &worked_ahead) {
                (Ok(a), Ok(b)) => assert_eq!(a.to_bits(), b.to_bits(), "bow {bow}"),
                (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "bow {bow}"),
                _ => panic!("bow {bow}: {one_by_one:?} vs {worked_ahead:?}"),
            }
            if bow < tol {
                assert!(one_by_one.is_ok(), "bow {bow}: {one_by_one:?}");
            } else {
                assert!(one_by_one.is_err(), "bow {bow}: {one_by_one:?}");
            }
        }
    }

    #[test]
    fn a_unit_weight_ruling_stays_on_the_exact_periodic_seam() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;

        let net = NlCurve::new(
            vec![
                CPoint::new(1.0, 0.0, NOZ, 1.0),
                CPoint::new(1.0, 2.0, NOZ, 1.0),
            ],
            1,
            vec![0.0, 0.0, 2.0, 2.0],
        )
        .unwrap();
        let curve = BSplineCurve::from_nurb(net, 2, false);
        let (_, _, _, min, max) = exact_nurbs_curve_data(&curve, true).unwrap();
        assert_eq!((min.x, max.x), (1.0, 1.0));
    }

    /// Of a piece and its UV curves, only the last trimmed has a knot a rounding past the
    /// interval's end, which its trim snaps the end onto. The three are trimmed to the one
    /// interval none of them snaps, the snapped one, so they end at the same parameter
    /// (trimmed in turn with one interval passed on, the first two ended at the unsnapped
    /// end).
    #[test]
    fn a_later_trims_knot_snap_is_given_to_the_curves_trimmed_before() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let knot = 0.5 + 2.0 * f64::EPSILON;
        let line = |dim: u64, knots: Vec<f64>, n: usize| {
            let pts = (0..n)
                .map(|i| CPoint::new(i as f64, 1.0, 0.0, NOW))
                .collect();
            Curve::from(BSplineCurve::from_nurb(
                NlCurve::new(pts, 1, knots).unwrap(),
                dim,
                false,
            ))
        };
        let piece = line(3, vec![0.0, 0.0, 1.0, 1.0], 2);
        let uv1 = line(2, vec![0.0, 0.0, 1.0, 1.0], 2);
        let uv2 = line(2, vec![0.0, 0.0, knot, 1.0, 1.0], 3);
        let ivl = Extent1d::from_min_max(0.25, 0.5);
        let common = common_trim_interval(&k, &[&piece, &uv1, &uv2], ivl, OP).unwrap();
        assert_eq!((common.min(), common.max()), (0.25, knot));
        let ends: Vec<f64> = [piece, uv1, uv2]
            .into_iter()
            .map(|mut c| {
                let mut at = common;
                c.trim(&k, &mut at, TrimMode::Notify).unwrap();
                assert_eq!(at, common);
                c.natural_interval().max()
            })
            .collect();
        assert_eq!(ends, vec![knot; 3]);
    }

    /// `mate_edges`' order: the 3D curve trimmed first has no knot near the interval, one
    /// UV curve a knot a rounding past its start, the other a rounding past its end. Each
    /// trim snaps its own end, so trimmed in turn with one interval passed on the 3D curve
    /// keeps both unsnapped ends and the first UV curve the unsnapped end: the edge's
    /// interval would not be its UV curves'. Trimmed to the common interval
    /// ([`trim_unsnapped`]) all three end together, and a trim to an interval its curve
    /// still snaps is refused.
    #[test]
    fn a_3d_curve_and_its_uv_curves_trimmed_to_the_common_interval_end_together() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let start = 0.25 + 2.0 * f64::EPSILON;
        let end = 0.5 + 2.0 * f64::EPSILON;
        let line = |dim: u64, knots: Vec<f64>, n: usize| {
            let pts = (0..n)
                .map(|i| CPoint::new(i as f64, 1.0, 0.0, NOW))
                .collect();
            Curve::from(BSplineCurve::from_nurb(
                NlCurve::new(pts, 1, knots).unwrap(),
                dim,
                false,
            ))
        };
        let c3 = line(3, vec![0.0, 0.0, 1.0, 1.0], 2);
        let uv1 = line(2, vec![0.0, 0.0, start, 1.0, 1.0], 3);
        let uv2 = line(2, vec![0.0, 0.0, end, 1.0, 1.0], 3);
        let ivl = Extent1d::from_min_max(0.25, 0.5);

        // in turn, one interval passed on: the 3D curve ends where no UV curve does
        let mut passed = ivl;
        let in_turn: Vec<Extent1d> = [&c3, &uv1, &uv2]
            .into_iter()
            .map(|c| {
                let mut c = c.copy(&k).unwrap();
                c.trim(&k, &mut passed, TrimMode::Notify).unwrap();
                c.natural_interval()
            })
            .collect();
        assert_eq!(
            (in_turn[0].min(), in_turn[0].max()),
            (0.25, 0.5),
            "the 3D curve keeps the unsnapped ends"
        );
        assert_eq!((in_turn[2].min(), in_turn[2].max()), (start, end));

        let common = common_trim_interval(&k, &[&c3, &uv1, &uv2], ivl, OP).unwrap();
        assert_eq!((common.min(), common.max()), (start, end));
        for c in [&c3, &uv1, &uv2] {
            let mut c = c.copy(&k).unwrap();
            trim_unsnapped(&k, &mut c, common, OP).unwrap();
            assert_eq!(c.natural_interval(), common);
        }
        // a curve whose own trim snaps an end within the snap tolerance (its knot 2 ulps
        // past 0.5) is reparametrised onto the interval asked: it ends there, at the point
        // of its own knot, every point of it kept
        let mut snapping = uv2.copy(&k).unwrap();
        trim_unsnapped(&k, &mut snapping, ivl, OP).unwrap();
        assert_eq!(snapping.natural_interval(), ivl);
        let at = |c: &Curve, t: f64| c.evaluate_point(&k, t).unwrap();
        assert_eq!(at(&snapping, 0.5), at(&uv2, end));
    }
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::vector2d::Vec2;
    use crate::geom::vector3d::Vec3;
    use crate::surface::plane::Plane;
    use crate::surface::sphere::Sphere;

    /// A whole sphere of radius 5 about the origin, its seam the half plane `y = 0`,
    /// `x > 0` (`u` 0 and 1).
    fn sphere(k: &Kernel) -> Surface {
        let frame = Axis2Placement::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        Surface::from(Sphere::create_canonical(k, &frame, 5.0).expect("sphere"))
    }

    fn plane(origin: Vec3, x: Vec3, y: Vec3) -> Surface {
        Surface::from(Plane::create_canonical(&Axis2Placement::new(origin, x, y)).expect("plane"))
    }

    /// The sphere and a plane through `(-0.5, 0, 0)` tilted about `y`, which cuts it in a
    /// circle round the sphere's axis (the axis meets the plane at `z = -5/3`) that starts
    /// off the seam and crosses it once, at `z` about `-4.9`.
    fn sphere_and_plane(k: &Kernel) -> (Surface, Surface) {
        let tilted = plane(
            Vec3::new(-0.5, 0.0, 0.0),
            Vec3::new(-0.3, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        (sphere(k), tilted)
    }

    /// The plane `z = 2`: its circle on the sphere starts on the seam.
    fn plane_z2() -> Surface {
        plane(
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
    }

    fn intersect(
        k: &Kernel,
        s: &Surface,
        o: &Surface,
    ) -> (SurfaceIntersection, Extent2d, Extent2d) {
        let d2 = o.natural_uv_domain_with_nurb(k).expect("domain");
        intersect_over(k, s, o, d2)
    }

    fn intersect_over(
        k: &Kernel,
        s: &Surface,
        o: &Surface,
        d2: Extent2d,
    ) -> (SurfaceIntersection, Extent2d, Extent2d) {
        let d1 = s.natural_uv_domain_with_nurb(k).expect("domain");
        let ssi = s
            .global_surface_intersect(k, &d1, o, &d2, [true, true], Some(1e-6), None)
            .expect("ssi");
        (ssi, d1, d2)
    }

    /// Whether `uv` is on a side of `d`.
    fn on_side(uv: Vec2, d: &Extent2d) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * (1.0 + b.abs());
        near(uv.x, d.u_min())
            || near(uv.x, d.u_max())
            || near(uv.y, d.v_min())
            || near(uv.y, d.v_max())
    }

    /// The pieces of the special case's one exact circle of `sphere` with `other` over
    /// `d2`, checked: each piece's UV curves are on the piece (sampled) and the piece is
    /// on both surfaces ([`curve_lies_on`]); no two pieces overlap; each end of a piece
    /// is a crossing (on a side of either domain) unless `closed_free`, when the circle
    /// crosses nothing and is one closed piece. The pieces' 3D ends, in order.
    fn checked_pieces(
        k: &Kernel,
        sphere: &Surface,
        other: &Surface,
        d2: Extent2d,
        closed_free: bool,
    ) -> Vec<(Vec3, Vec3)> {
        let (mut ssi, d1, d2) = intersect_over(k, sphere, other, d2);
        // the special case: one whole exact circle, no UV curves
        assert_eq!(ssi.curves_3d.len(), 1);
        assert!(ssi.surface1_uv_curves[0].is_none() && ssi.surface2_uv_curves[0].is_none());
        ssi.clip_exact_curves(k, sphere, &d1, other, &d2, 1e-6)
            .expect("clip");
        let mut ends = Vec::new();
        let mut intervals = Vec::new();
        for (i, piece) in ssi.curves_3d.iter().enumerate() {
            let ivl = piece.natural_interval();
            let uv1 = ssi.surface1_uv_curves[i]
                .as_ref()
                .expect("uv on the sphere");
            let uv2 = ssi.surface2_uv_curves[i].as_ref().expect("uv on the other");
            // the deviation is the certified bound: within the tolerance, and at least
            // every sampled distance of the lifts from the piece
            let deviation = ssi.deviations[i];
            assert!(deviation <= 1e-6, "deviation {deviation}");
            for j in 0..=200 {
                let t = ivl.evaluate(f64::from(j) / 200.0);
                let p = piece.evaluate_point(k, t).expect("point");
                for (uv, s) in [(uv1, sphere), (uv2, other)] {
                    let q = uv.evaluate_point(k, t).expect("uv");
                    let on = s.evaluate_point(k, Vec2::new(q.x, q.y)).expect("on");
                    let d = (on - p).length();
                    assert!(d <= deviation + 1e-12, "{d} above the bound {deviation}");
                }
            }
            for j in 0..=8 {
                let t = ivl.evaluate(f64::from(j) / 8.0);
                let p = piece.evaluate_point(k, t).expect("point");
                for (uv, s) in [(uv1, sphere), (uv2, other)] {
                    let q = uv.evaluate_point(k, t).expect("uv");
                    let on = s.evaluate_point(k, Vec2::new(q.x, q.y)).expect("on");
                    assert!((on - p).length() <= 1e-6, "{} off", (on - p).length());
                }
            }
            for s in [sphere, other] {
                assert!(on_implicit(piece, &implicit_of(s).unwrap()).unwrap());
            }
            for t in [ivl.min(), ivl.max()] {
                let (a, b) = (
                    uv1.evaluate_point(k, t).expect("uv"),
                    uv2.evaluate_point(k, t).expect("uv"),
                );
                let crossing =
                    on_side(Vec2::new(a.x, a.y), &d1) || on_side(Vec2::new(b.x, b.y), &d2);
                assert!(
                    crossing || closed_free,
                    "piece {i} ends at {t}, not at a crossing"
                );
            }
            intervals.push(ivl);
            ends.push((
                piece.evaluate_point(k, ivl.min()).expect("start"),
                piece.evaluate_point(k, ivl.max()).expect("end"),
            ));
        }
        for (i, a) in intervals.iter().enumerate() {
            for b in intervals.iter().skip(i + 1) {
                assert!(a.max() <= b.min() || b.max() <= a.min(), "pieces overlap");
            }
        }
        ends
    }

    fn same(a: Vec3, b: Vec3) -> bool {
        (a - b).length() <= 1e-12 * 5.0
    }

    #[test]
    fn a_circle_across_the_seam_once_is_one_closed_piece_from_the_seam() {
        let k = Kernel::default();
        let (sphere, tilted) = sphere_and_plane(&k);
        let d2 = tilted.natural_uv_domain_with_nurb(&k).expect("domain");
        let ends = checked_pieces(&k, &sphere, &tilted, d2, false);
        // one seam-to-seam piece, all the way round (not split at the circle's own start)
        assert_eq!(ends.len(), 1);
        let (start, end) = ends[0];
        assert!(same(start, end));
        assert!(start.y.abs() <= 1e-9 && start.x > 0.0 && start.z < -4.8);
    }

    #[test]
    fn a_circle_starting_on_the_seam_is_one_piece_given_once() {
        let k = Kernel::default();
        let sphere = sphere(&k);
        let h = plane_z2();
        let d2 = h.natural_uv_domain_with_nurb(&k).expect("domain");
        let ends = checked_pieces(&k, &sphere, &h, d2, false);
        assert_eq!(ends.len(), 1);
        let (start, end) = ends[0];
        assert!(same(start, end));
        assert!(same(start, Vec3::new(21.0_f64.sqrt(), 0.0, 2.0)));
    }

    #[test]
    fn a_circle_starting_on_the_seam_over_a_quadrant_is_its_quarter_once() {
        let k = Kernel::default();
        let sphere = sphere(&k);
        let h = plane_z2();
        let quadrant = Extent2d::from_points(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0));
        let ends = checked_pieces(&k, &sphere, &h, quadrant, false);
        assert_eq!(ends.len(), 1);
        let r = 21.0_f64.sqrt();
        let (start, end) = ends[0];
        assert!(same(start, Vec3::new(r, 0.0, 2.0)), "{start:?}");
        assert!(same(end, Vec3::new(0.0, r, 2.0)), "{end:?}");
    }

    #[test]
    fn a_circle_across_the_seam_twice_is_two_pieces_between_the_crossings() {
        let k = Kernel::default();
        let sphere = sphere(&k);
        // the plane x = 1: a circle off the axis, across the seam at z = +-sqrt(24)
        let v = plane(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let d2 = v.natural_uv_domain_with_nurb(&k).expect("domain");
        let ends = checked_pieces(&k, &sphere, &v, d2, false);
        assert_eq!(ends.len(), 2);
        let z = 24.0_f64.sqrt();
        let (top, bottom) = (Vec3::new(1.0, 0.0, z), Vec3::new(1.0, 0.0, -z));
        // consecutive: the one's end the other's start, each a seam crossing
        assert!(same(ends[0].1, ends[1].0) && same(ends[1].1, ends[0].0));
        for (a, b) in ends {
            assert!((same(a, top) && same(b, bottom)) || (same(a, bottom) && same(b, top)));
        }
    }

    #[test]
    fn a_circle_crossing_no_seam_is_one_closed_piece() {
        let k = Kernel::default();
        let sphere = sphere(&k);
        // the plane y = 1: a circle on the side of the sphere away from its seam
        let w = plane(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let d2 = w.natural_uv_domain_with_nurb(&k).expect("domain");
        let ends = checked_pieces(&k, &sphere, &w, d2, true);
        assert_eq!(ends.len(), 1);
        assert!(same(ends[0].0, ends[0].1));
    }

    /// The drop itself: a circle starting on the sphere's seam, on a `v` iso line, drops
    /// to that iso line once (the seam's other point is the same point of it).
    #[test]
    fn the_drop_of_an_iso_circle_starting_on_the_seam_gives_it_once() {
        let k = Kernel::default();
        let sphere = sphere(&k);
        let h = plane_z2();
        let (ssi, d1, _) = intersect(&k, &sphere, &h);
        let circle = &ssi.curves_3d[0];
        let on = sphere
            .drop_and_trim_curve::<NoObject>(
                &k,
                &d1,
                circle,
                &circle.natural_interval(),
                1e-6,
                true,
                true,
                None,
            )
            .expect("drop");
        assert_eq!(on.uv_curves.len(), 1);
    }

    /// A full circular edge (a hemisphere's base circle `z = 2` when its base plane moves
    /// there) is covered by one piece: trimming that piece to the closed edge's whole span
    /// gives the circle, so the edge is mated.
    #[test]
    fn a_full_circular_edge_is_mateable_on_its_one_piece() {
        let k = Kernel::default();
        let sphere = sphere(&k);
        let h = plane_z2();
        let (mut ssi, d1, d2) = intersect(&k, &sphere, &h);
        let whole = ssi.curves_3d[0].natural_interval();
        ssi.clip_exact_curves(&k, &sphere, &d1, &h, &d2, 1e-6)
            .expect("clip");
        assert_eq!(ssi.curves_3d.len(), 1);
        let mut piece = ssi.curves_3d[0].copy(&k).expect("copy");
        let mut span = piece.natural_interval();
        assert!(span == whole, "{span:?}");
        piece
            .trim(&k, &mut span, TrimMode::Notify)
            .expect("trimmed to the closed edge");
        let r = 21.0_f64.sqrt();
        for j in 0..=16 {
            let p = piece
                .evaluate_point(&k, span.evaluate(f64::from(j) / 16.0))
                .expect("p");
            assert!(((p - Vec3::new(0.0, 0.0, 2.0)).length() - r).abs() <= 1e-12 * 5.0);
            assert!((p.z - 2.0).abs() <= 1e-12 * 5.0);
        }
    }

    #[test]
    fn a_circle_moved_off_its_sphere_is_refused() {
        let k = Kernel::default();
        let (sphere, plane) = sphere_and_plane(&k);
        let (ssi, _, _) = intersect(&k, &sphere, &plane);
        let circle = &ssi.curves_3d[0];
        let on = implicit_of(&sphere).unwrap();
        assert!(on_implicit(circle, &on).unwrap());
        // the same sphere 1e-9 larger: the circle is not on it
        let Implicit::Sphere { centre, radius } = on else {
            panic!("a sphere")
        };
        let moved = Implicit::Sphere {
            centre,
            radius: radius + 1e-9,
        };
        assert!(!on_implicit(circle, &moved).unwrap());
    }

    /// The flat net `S(u, v) = (u, v, 0)` over the unit square, the line `C(t) = (t, 1/2,
    /// 0)` over `[0, 1]`, and a cubic UV curve `(t, 1/2 + 3 c t (1 - t))`: its lift is
    /// `3 c t (1 - t)` from the line, largest (`3 c / 4`) at `t = 1/2`.
    fn bumped_lift(k: &Kernel, c: f64) -> Result<f64> {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let net = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.0, NOW))
                    .collect()
            })
            .collect();
        let unit = vec![0.0, 0.0, 1.0, 1.0];
        let flat = Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(net, 1, 1, unit.clone(), unit.clone()).unwrap(),
            false,
        ));
        let line = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(0.0, 0.5, 0.0, NOW),
                    CPoint::new(1.0, 0.5, 0.0, NOW),
                ],
                1,
                unit,
            )
            .unwrap(),
            3,
            false,
        ));
        let vs = [0.5, 0.5 + c, 0.5 + c, 0.5];
        let uv = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]
                    .into_iter()
                    .zip(vs)
                    .map(|(u, v)| CPoint::new(u, v, 0.0, NOW))
                    .collect(),
                3,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        certified_lift(k, &flat, &uv, &line, Extent1d::from_min_max(0.0, 1.0), 1e-6)
    }

    #[test]
    fn a_lift_off_its_curve_between_the_ends_is_refused() {
        let k = Kernel::default();
        // on the line at both ends, 1e-5 off it in the middle
        let err = bumped_lift(&k, 4.0 / 3.0 * 1e-5).unwrap_err();
        assert!(matches!(err, SolidError::Unsupported { operation: OP, .. }));
    }

    #[test]
    fn a_lift_within_the_tolerance_is_bounded_above_its_largest_distance() {
        let k = Kernel::default();
        let bound = bumped_lift(&k, 4.0 / 3.0 * 0.25e-6).unwrap();
        assert!((0.25e-6..=1e-6).contains(&bound), "{bound}");
    }

    /// The rounding the enclosure carries for this fixture: one part `[0, 1]` (no inner
    /// knots; its bound is under the tolerance at once), its Taylor form (`lift_over`)
    /// with `r = 1/2`, every interval operation widened by `2.3e-16 |x|` on each side
    /// (`round_down`, `round_up`), exact or not. The UV cubic's `u''([0, 1])`, from its
    /// Taylor polynomial at `1/2` with third-derivative basis values up to 18 in size, is
    /// about `4.4e-13` wide, times `r^2 / 2 = 1/8`: about `5.7e-14` in x, with `g(m)`
    /// (`1.5e-14`) and `g'(m) [-r, r]` (`2.7e-14`); y the same way, from `v''`. That
    /// gives x `9.89e-14`, y `5.38e-14`, and a norm of `1.1253786587070681e-13`: this
    /// operation sequence replayed in IEEE doubles gives that bound to the bit. The
    /// lift's true distance is the rounding of the control points `1/3` and `2/3`, under
    /// `1e-16`.
    const EXACT_LIFT_ROUNDING: f64 = 1.1253786587070681e-13;

    #[test]
    fn an_exact_lift_is_bounded_by_rounding() {
        let k = Kernel::default();
        let bound = bumped_lift(&k, 0.0).unwrap();
        assert!((0.0..=EXACT_LIFT_ROUNDING).contains(&bound), "{bound}");
    }

    #[test]
    fn a_clamped_plane_keeps_the_derivative_along_its_boundary() {
        use crate::curve::line::Line;
        let mut plane = Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap();
        plane
            .adjust_step_uv_domain(&Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0))
            .unwrap();
        plane.set_out_of_bounds_enabled(false);
        let plane = Surface::from(plane);
        let k = Kernel::default();
        let span = Extent1d::from_raw(0.0, 1.0);
        let tol = 1e-7;
        for swap in [false, true] {
            let point = |along, across| {
                if swap {
                    Vec3::new(across, along, 0.0)
                } else {
                    Vec3::new(along, across, 0.0)
                }
            };
            let line = |a, b, dim| Curve::from(Line::from_points(a, b, dim));
            // Only the transverse parameter crosses the boundary. Its clamped
            // displacement is at most 1e-12 along the entire affine segment.
            let uv = line(point(0.125, -1e-12), point(0.875, 1e-12), 2);
            let boundary = line(point(0.125, 0.0), point(0.875, 0.0), 3);
            assert!(certified_lift(&k, &plane, &uv, &boundary, span, tol).unwrap() <= tol);
            let offset = line(point(0.125, 2.0 * tol), point(0.875, 2.0 * tol), 3);
            assert_eq!(
                certified_lift(&k, &plane, &uv, &offset, span, tol).unwrap_err(),
                lift_too_far()
            );
        }
    }

    #[test]
    fn a_curve_on_a_surface_that_is_not_analytic_is_refused() {
        let k = Kernel::default();
        let (sphere, plane) = sphere_and_plane(&k);
        let (mut ssi, d1, d2) = intersect(&k, &sphere, &plane);
        // the plane's own B-spline net: the same points, no analytic kind
        let SurfaceKind::Plane(p) = plane.kind() else {
            panic!("a plane")
        };
        let nurbs = Surface::from(p.base().clone());
        let err = ssi
            .clip_exact_curves(&k, &sphere, &d1, &nurbs, &d2, 1e-6)
            .unwrap_err();
        assert!(matches!(err, SolidError::Unsupported { operation: OP, .. }));
    }

    #[test]
    fn certified_lift_checks_supremum_on_plane_bspline_and_offset() {
        use crate::curve::line::Line;
        use crate::math::Point3;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::offset_surface::{OffsetSurface, SS_UNKNOWN};

        let k = Kernel::default();
        let tol = 1e-5;
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let uvc = Curve::from(Line::from_points(
            Point3::new(0.0, 0.5, NOZ),
            Point3::new(1.0, 0.5, NOZ),
            2,
        ));

        // 1. Plane z = 0 with cubic `c3(t) = (t, 0.5, (9/4) * peak * 3 t (1 - t)^2)`:
        //    peaks at `t = 1/3` (`peak`), while `g(0) = 0`, `g(0.5) = (27/32) * peak`, `g(1) = 0`.
        let make_bumped_line = |peak: f64| -> Curve {
            let z1 = 2.25 * peak;
            let pw = vec![
                CPoint::new(0.0, 0.5, 0.0, NOW),
                CPoint::new(1.0 / 3.0, 0.5, z1, NOW),
                CPoint::new(2.0 / 3.0, 0.5, 0.0, NOW),
                CPoint::new(1.0, 0.5, 0.0, NOW),
            ];
            let nl = NlCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 3, false))
        };
        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let bound_ok =
            certified_lift(&k, &plane, &uvc, &make_bumped_line(0.9 * tol), ivl, tol).unwrap();
        assert!((0.9 * tol..=tol).contains(&bound_ok), "{bound_ok}");
        let bumped_over = make_bumped_line(1.1 * tol);
        // Endpoints and midpoint are all strictly below `tol` (`0`, `0.928 * tol`, `0`),
        // yet the supremum at `t = 1/3` is `1.1 * tol > tol`.
        assert!(bumped_over.evaluate_point(&k, 0.5).unwrap().z < tol);
        let err_over = certified_lift(&k, &plane, &uvc, &bumped_over, ivl, tol).unwrap_err();
        assert!(matches!(
            err_over,
            SolidError::Unsupported { operation: OP, .. }
        ));

        // 2. Curved quadratic B-spline surface `S(u, v) = (u, v, 0.5 u^2)` (`u, v in [0, 1]`)
        //    and 3. procedural `OffsetSurface` at distance `d = 0.4` over `S`.
        let srf_cpts = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(0.5, 0.0, 0.0, NOW),
                CPoint::new(0.5, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.5, NOW),
                CPoint::new(1.0, 1.0, 0.5, NOW),
            ],
        ];
        let nl_srf = NlSurface::new(
            srf_cpts,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let curved_srf = Surface::from(BSplineSurface::from_nurb(nl_srf, false));
        let make_curved_c3 = |peak: f64| -> Curve {
            let z1 = 2.25 * peak;
            let pw = vec![
                CPoint::new(0.0, 0.5, 0.0, NOW),
                CPoint::new(1.0 / 3.0, 0.5, z1, NOW),
                CPoint::new(2.0 / 3.0, 0.5, 1.0 / 6.0, NOW),
                CPoint::new(1.0, 0.5, 0.5, NOW),
            ];
            let nl = NlCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 3, false))
        };
        assert!(
            certified_lift(&k, &curved_srf, &uvc, &make_curved_c3(0.9 * tol), ivl, tol).is_ok()
        );
        assert!(matches!(
            certified_lift(&k, &curved_srf, &uvc, &make_curved_c3(1.15 * tol), ivl, tol),
            Err(SolidError::Unsupported { operation: OP, .. })
        ));

        let offset_srf =
            Surface::from(OffsetSurface::new(&k, 0.4, curved_srf, true, SS_UNKNOWN).unwrap());
        let dom = offset_srf.natural_uv_domain_with_nurb(&k).unwrap();
        let p0 = offset_srf
            .evaluate_point(&k, Point2::new(0.5, 0.0))
            .unwrap();
        let p1 = offset_srf
            .evaluate_point(&k, Point2::new(0.5, 1.0))
            .unwrap();
        let exact_3d = Curve::from(Line::from_points(p0, p1, 3));
        let dropped = offset_srf
            .drop_curve::<NoObject>(&k, &dom, &exact_3d, &ivl, tol, false, None, true)
            .unwrap();
        let dropped_uv = dropped.uv_curves.into_iter().next().unwrap();
        assert!(certified_lift(&k, &offset_srf, &dropped_uv, &exact_3d, ivl, tol).is_ok());

        let z_bump = 2.25 * 1.15 * tol;
        let bumped_pw = vec![
            CPoint::new(p0.x, p0.y, p0.z, NOW),
            CPoint::new(
                (2.0 * p0.x + p1.x) / 3.0,
                (2.0 * p0.y + p1.y) / 3.0,
                (2.0 * p0.z + p1.z) / 3.0 + z_bump,
                NOW,
            ),
            CPoint::new(
                (p0.x + 2.0 * p1.x) / 3.0,
                (p0.y + 2.0 * p1.y) / 3.0,
                (p0.z + 2.0 * p1.z) / 3.0,
                NOW,
            ),
            CPoint::new(p1.x, p1.y, p1.z, NOW),
        ];
        let bumped_nl =
            NlCurve::new(bumped_pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
        let bumped_off_3d = Curve::from(BSplineCurve::from_nurb(bumped_nl, 3, false));
        assert!(matches!(
            certified_lift(&k, &offset_srf, &dropped_uv, &bumped_off_3d, ivl, tol),
            Err(SolidError::Unsupported { operation: OP, .. })
        ));
    }

    #[test]
    fn certified_lift_refuses_procedural_blend_and_offset_of_blend() {
        use crate::blend::fillet_section::recertify::net_of_definition;
        use crate::blend::fillet_section::section::GnSectionFsg;
        use crate::curve::line::Line;
        use crate::math::Point3;
        use crate::surface::offset_surface::{OffsetSurface, SS_UNKNOWN};
        use crate::surface::procedural_blend::{BlendDefinitionInput, ProceduralBlend};

        let k = Kernel::default();

        let (l, r) = (10.0, 2.0);
        let o = Point3::new(0.0, 0.0, 0.0);
        let bilinear = |p: [Point3; 4]| {
            BSplineSurface::create_bilinear_surface(p[0], p[1], p[2], p[3]).unwrap()
        };
        let supp_a = Surface::from(bilinear([
            o,
            Point3::new(2.0 * l, 0.0, 0.0),
            Point3::new(0.0, 0.0, l),
            Point3::new(2.0 * l, 0.0, l),
        ]));
        let supp_b = Surface::from(bilinear([
            o,
            Point3::new(2.0 * l, 0.0, 0.0),
            Point3::new(0.0, l, 0.0),
            Point3::new(2.0 * l, l, 0.0),
        ]));
        let toy = bilinear([
            o,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        ]);
        let seg = |a: Point3, b: Point3| BSplineCurve::create_line_segment(3, a, b).unwrap();
        let leader = seg(Point3::new(0.0, r, r), Point3::new(l, r, r));
        let seed = seg(Point3::new(0.0, r / l, 0.0), Point3::new(0.5, r / l, 0.0));
        let input = BlendDefinitionInput {
            supports: [&supp_a, &supp_b],
            sides: [-1.0, 1.0],
            offsets: [r, r],
            law: None,
            order: 2,
            thumbweight: 0.5,
            leader: &leader,
            seeds: [&seed, &seed],
            bound: 1e-3,
            chamfer: None,
        };
        let valid = |n: u32, w: f64| GnSectionFsg::is_valid(n as usize, w);
        let uncert = ProceduralBlend::create(&k, &toy, &input, valid).unwrap();
        let (net, bound) = net_of_definition(&k, &uncert, 1e-12).unwrap();
        let pb = ProceduralBlend::create(&k, &net, &BlendDefinitionInput { bound, ..input }, valid)
            .unwrap();
        let pb_srf = Surface::from(pb);
        let dom = pb_srf.natural_uv_domain_with_nurb(&k).unwrap();
        let (u0, u1) = (dom.min().x, dom.max().x);
        let vm = 0.5 * (dom.min().y + dom.max().y);

        let p0 = pb_srf.evaluate_point(&k, Point2::new(u0, vm)).unwrap();
        let p1 = pb_srf.evaluate_point(&k, Point2::new(u1, vm)).unwrap();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let c3 = Curve::from(Line::from_points(p0, p1, 3));
        let uvc = Curve::from(Line::from_points(
            Point3::new(u0, vm, NOZ),
            Point3::new(u1, vm, NOZ),
            2,
        ));

        let net_srf = Surface::from(net);
        assert!(certified_lift(&k, &net_srf, &uvc, &c3, ivl, 1e-3).is_ok());
        assert!(matches!(
            certified_lift(&k, &pb_srf, &uvc, &c3, ivl, 1e-3),
            Err(SolidError::Unsupported {
                operation: OP,
                reason: APPROXIMATE_NET_REASON,
            })
        ));

        let off_pb = Surface::from(OffsetSurface::new(&k, 0.2, pb_srf, true, SS_UNKNOWN).unwrap());
        let q0 = off_pb.evaluate_point(&k, Point2::new(u0, vm)).unwrap();
        let q1 = off_pb.evaluate_point(&k, Point2::new(u1, vm)).unwrap();
        let c3_off = Curve::from(Line::from_points(q0, q1, 3));
        assert!(matches!(
            certified_lift(&k, &off_pb, &uvc, &c3_off, ivl, 1e-3),
            Err(SolidError::Unsupported {
                operation: OP,
                reason: APPROXIMATE_NET_REASON,
            })
        ));
    }

    #[test]
    fn certified_lift_outward_rounding_unbounded_cone_and_depth_cap() {
        use crate::curve::line::Line;
        use crate::math::Point3;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::cone::Cone;
        use crate::surface::offset_surface::OffsetSurface;

        let k = Kernel::default();
        let shift = 1e6_f64;
        let tol = 1e-5_f64;
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let srf_cpts = vec![
            vec![
                CPoint::new(shift, shift, shift, NOW),
                CPoint::new(shift, shift + 1.0, shift, NOW),
            ],
            vec![
                CPoint::new(shift + 0.5, shift, shift, NOW),
                CPoint::new(shift + 0.5, shift + 1.0, shift, NOW),
            ],
            vec![
                CPoint::new(shift + 1.0, shift, shift + 0.5, NOW),
                CPoint::new(shift + 1.0, shift + 1.0, shift + 0.5, NOW),
            ],
        ];
        let nl_srf = NlSurface::new(
            srf_cpts,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let shifted_srf = Surface::from(BSplineSurface::from_nurb(nl_srf, false));
        let uvc = Curve::from(Line::from_points(
            Point3::new(0.0, 0.5, NOZ),
            Point3::new(1.0, 0.5, NOZ),
            2,
        ));
        let make_shifted_c3 = |peak: f64| -> Curve {
            let pw = vec![
                CPoint::new(shift, shift + 0.5, shift, NOW),
                CPoint::new(shift + 1.0 / 3.0, shift + 0.5, shift + 2.25 * peak, NOW),
                CPoint::new(shift + 2.0 / 3.0, shift + 0.5, shift + 1.0 / 6.0, NOW),
                CPoint::new(shift + 1.0, shift + 0.5, shift + 0.5, NOW),
            ];
            let nl = NlCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 3, false))
        };
        assert!(certified_lift(
            &k,
            &shifted_srf,
            &uvc,
            &make_shifted_c3(0.9 * tol),
            ivl,
            tol
        )
        .is_ok());
        assert!(matches!(
            certified_lift(
                &k,
                &shifted_srf,
                &uvc,
                &make_shifted_c3(1.15 * tol),
                ivl,
                tol
            ),
            Err(SolidError::Unsupported { operation: OP, .. })
        ));

        // `WR-713`: an asymmetric unbounded inside-out `Cone` is parameterised as its NURB
        let cone_srf = Surface::from(
            Cone::new_unbounded(&k, Point3::ZERO, Vec3::X, Vec3::Y, 5.0, 30.0, false, true)
                .unwrap(),
        );
        assert!(exact_nurbs_surface(&k, &cone_srf).unwrap().is_some());

        // Rational curve homogeneous-to-Cartesian rounding and `LIFT_MAX_DEPTH` cap refusal:
        // with weight `3.0`, adjacent homogeneous coordinates `wx_a` and `wx_b` (`+1` ULP)
        // near `1e6` map to the identical `canonical()` float via `x * (1.0 / 3.0)`, while
        // `exact_nurbs_curve_data` preserves raw `gw_nurb()` homogeneous `CPoint`s. Below
        // `Ivl`'s rounding width at `x ~ 3.33e5` (`tol = 1e-11`), subdivision reaches
        // `LIFT_MAX_DEPTH` and refuses with `lift_not_certified()`.
        let step_ulp = |x: f64| f64::from_bits(x.to_bits() + 1);
        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let w = 3.0_f64;
        let wx_a = step_ulp(1_000_000.0);
        let wx_b = step_ulp(wx_a);
        assert_eq!(wx_a * (1.0 / w), wx_b * (1.0 / w));
        let rat_3d = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![CPoint::new(wx_a, 0.0, 0.0, w), CPoint::new(wx_a, w, 0.0, w)],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let rat_uv = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![CPoint::new(wx_b, 0.0, NOZ, w), CPoint::new(wx_b, w, NOZ, w)],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        let (CurveKind::BSpline(b3), CurveKind::BSpline(b2)) = (rat_3d.kind(), rat_uv.kind())
        else {
            panic!("expected rational B-spline curves");
        };
        assert_eq!(
            b3.canonical().unwrap().control_points,
            b2.canonical().unwrap().control_points,
        );
        assert_ne!(
            exact_nurbs_curve_data(b3, false).unwrap().0.pw,
            exact_nurbs_curve_data(b2, true).unwrap().0.pw,
        );
        assert_eq!(
            certified_lift(&k, &plane, &rat_uv, &rat_3d, ivl, 1e-11).unwrap_err(),
            lift_not_certified(),
        );
        assert!(certified_lift(&k, &plane, &rat_uv, &rat_3d, ivl, 1e-8).is_ok());

        // Boundary iso-line (`u = 0`) on `OffsetSurface` with `allow_extension = true`, and
        // end-span extrapolation past `[0, 1]` on `BSplineSurface`.
        let unit_patch = BSplineSurface::from_nurb(
            NlSurface::new(
                vec![
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, NOW),
                        CPoint::new(0.0, 1.0, 0.0, NOW),
                    ],
                    vec![
                        CPoint::new(1.0, 0.0, 0.0, NOW),
                        CPoint::new(1.0, 1.0, 0.0, NOW),
                    ],
                ],
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            true,
        );
        let bsp_srf = Surface::from(unit_patch);
        let mut off = OffsetSurface::new(&k, 2.0, bsp_srf.clone(), true, 0).unwrap();
        off.set_allow_extension(true);
        let off_srf = Surface::from(off);
        let iso_u0 = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, NOZ),
            Point3::new(0.0, 1.0, NOZ),
            2,
        ));
        let off_edge_ok = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, 2.0),
            Point3::new(0.0, 1.0, 2.0),
            3,
        ));
        let off_edge_bad = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, 2.0),
            Point3::new(0.0, 1.0, 2.001),
            3,
        ));
        assert!(certified_lift(&k, &off_srf, &iso_u0, &off_edge_ok, ivl, 1e-12).is_ok());
        assert_eq!(
            certified_lift(&k, &off_srf, &iso_u0, &off_edge_bad, ivl, 1e-12).unwrap_err(),
            lift_too_far(),
        );
        let uv_extrap = Curve::from(Line::from_points(
            Point3::new(0.5, -0.25, NOZ),
            Point3::new(0.5, 1.25, NOZ),
            2,
        ));
        let c3_extrap = Curve::from(Line::from_points(
            Point3::new(0.5, -0.25, 0.0),
            Point3::new(0.5, 1.25, 0.0),
            3,
        ));
        assert!(certified_lift(&k, &bsp_srf, &uv_extrap, &c3_extrap, ivl, 1e-12).is_ok());
    }

    /// The certificate's refusal that subdivides the span is its cause: a face's weights
    /// not proved positive over a wide box. Another failure the certificate reports with
    /// the same status (a box without pieces, a defect) passes on.
    #[test]
    fn certificate_subdivides_on_a_weight_not_proved_positive() {
        let op = "blend::fillet_section::certificate";
        let weight = SolidError::blend(
            op,
            BlendFailure::SectionNotProved(SectionProof::FaceWeightPositive),
        );
        assert!(matches!(partials_or_subdivide(Err(weight)), Ok(None)));
        let defect = crate::blend::fillet_section::certificate::no_part_of_the_box(op);
        assert!(partials_or_subdivide(Err(defect)).is_err());
    }

    /// `Nurbs::of`'s refusals of a net are its causes: no NURB, a degree below one or a
    /// weight not positive, knots and a net that do not agree. A knot vector it cannot
    /// read (an invalid input) is not one.
    #[test]
    fn a_refused_net_is_one_of_nurbs_ofs_causes() {
        use crate::error::blend::SectionLimit;
        let op = "blend::fillet_section::station";
        for refused in [
            SolidError::b_spline(op, BSplineFailure::NoNurbsForm),
            SolidError::blend(
                op,
                BlendFailure::SectionUnsupported(SectionLimit::DegreeBelowOne),
            ),
            SolidError::blend(op, BlendFailure::Defect { why: "a net" }),
        ] {
            assert!(is_net_refused(&refused), "{refused:?}");
        }
        assert!(!is_net_refused(&SolidError::InvalidInput {
            operation: op,
            reason: "a knot vector too short",
        }));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
