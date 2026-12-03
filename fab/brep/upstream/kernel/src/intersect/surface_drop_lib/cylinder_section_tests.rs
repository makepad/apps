
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)] // test helpers

    use super::*;
    use crate::curve::ellipse::{Ellipse, EllipseOptions};

    #[test]
    fn join_rejects_nan_domain_bounds() {
        let pieces = [Piece {
            t: [0.0, 1.0],
            segment: 0,
            ctrl: vec![[0.0, 0.0, 1.0], [1.0, 1.0, 1.0]],
        }];
        for domain in [
            Extent2d::from_bounds(f64::NAN, 0.0, 1.0, 1.0),
            Extent2d::from_bounds(0.0, 0.0, f64::NAN, 1.0),
            Extent2d::from_bounds(0.0, f64::NAN, 1.0, 1.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, f64::NAN),
        ] {
            assert!(matches!(
                join(&pieces, &domain, 0.0),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    /// Check test #15's pole tolerance (`SM_ZONE_TOL_3D / 10`).
    const CHECK_POLE: f64 = ZONE_TOL_3D / 10.0;

    /// The cylinder's radius, as #1529's tubes.
    const R: f64 = 16.0;
    /// How far the UV curve lifted onto the cylinder may be from the curve: round-off
    /// (WR-680's trims are 4e-15 to 1.1e-14 off their edges).
    const EXACT_GAP: f64 = 1e-12;

    /// The cylinder of radius [`R`] about z from 0 to 20, with its NURB, and its domain.
    fn cylinder(k: &Kernel) -> (Surface, Extent2d) {
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            R,
            0.0,
            360.0,
            20.0,
            false,
            false,
            false,
        );
        c.make_nurb(k).unwrap();
        let s = Surface::from(c);
        let d = s.natural_uv_domain_with_nurb(k).unwrap();
        (s, d)
    }

    /// The whole ellipse the plane through `(0, 0, 10)` tilted `tilt` radians about the
    /// direction `turn` radians from x cuts from the cylinder: its NURB's knots lie
    /// over the directions `turn`, `turn + 90` degrees, ..., while the cylinder's
    /// segment joints lie over 0, 90 degrees, ..., so each knot is `R turn` from a
    /// joint crossing.
    fn section(k: &Kernel, turn: f64, tilt: f64) -> Curve {
        let x = Vec3::new(det::cos(turn), det::sin(turn), 0.0);
        let y = Vec3::new(
            -det::sin(turn) * det::cos(tilt),
            det::cos(turn) * det::cos(tilt),
            det::sin(tilt),
        );
        let e = Ellipse::new(
            k,
            Point3::new(0.0, 0.0, 10.0),
            x,
            y,
            Extent1d::from_min_max(0.0, 360.0),
            R,
            R / det::cos(tilt),
            &EllipseOptions::default(),
        )
        .unwrap();
        Curve::from(e)
    }

    /// The exact UV curve of [`section`] over `[0.05, 0.95]` of its NURB's `[0, 1]`
    /// (the whole ellipse crosses the cylinder's seam, which the construction refuses):
    /// the knots 0.25, 0.5 and 0.75 and the crossings of the joints next to them are
    /// inside; panics where there is none.
    fn exact(k: &Kernel, turn: f64, tilt: f64) -> (Surface, Curve, BSplineCurve) {
        let (s, d) = cylinder(k);
        let c = section(k, turn, tilt);
        let ivl = Extent1d::from_min_max(0.05, 0.95);
        let uv = exact_uv_curve(k, &s, &d, &c, &ivl).unwrap();
        let uv = uv.unwrap_or_else(|| panic!("turn {turn}: no exact UV curve"));
        (s, c, uv)
    }

    /// The largest distance from the curve of the UV curve lifted onto the surface, at
    /// the UV curve's knots and 400 samples.
    fn lift_gap(k: &Kernel, s: &Surface, c: &Curve, uv: &BSplineCurve) -> f64 {
        let ivl = uv.natural_interval();
        let (knots, _) = uv.knots(None).unwrap();
        let samples = (0..=400).map(|i| ivl.min() + ivl.length() * f64::from(i) / 400.0);
        knots
            .into_iter()
            .chain(samples)
            .map(|t| {
                let p = uv.evaluate_point(t).unwrap();
                let on_surface = s.evaluate_point(k, Point2::new(p.x, p.y)).unwrap();
                on_surface.distance(c.evaluate_point(k, t).unwrap())
            })
            .fold(0.0, f64::max)
    }

    /// The shortest knot span of the UV curve, as the distance between its ends lifted
    /// onto the surface.
    fn shortest_span(k: &Kernel, s: &Surface, uv: &BSplineCurve) -> f64 {
        let (knots, _) = uv.knots(None).unwrap();
        let lifted: Vec<Point3> = knots
            .iter()
            .map(|&t| {
                let p = uv.evaluate_point(t).unwrap();
                s.evaluate_point(k, Point2::new(p.x, p.y)).unwrap()
            })
            .collect();
        lifted
            .windows(2)
            .map(|w| w[0].distance(w[1]))
            .fold(f64::INFINITY, f64::min)
    }

    /// #2427: a section whose knots fall `R * 1e-8` (1.6e-7) from the joint crossings,
    /// within a pole, as #1529's ellipse does at a 1e-6 gap. The UV curve keeps no span
    /// that check test #15 reports as a pole, and stays on the curve to round-off.
    #[test]
    fn a_joint_within_a_pole_of_a_knot_leaves_no_pole_span() {
        let k = Kernel::default();
        let turn = 1e-8;
        assert!(R * turn < CHECK_POLE);
        let (s, c, uv) = exact(&k, turn, 0.5);
        let gap = lift_gap(&k, &s, &c, &uv);
        assert!(gap < EXACT_GAP, "{gap} off the curve");
        let shortest = shortest_span(&k, &s, &uv);
        assert!(shortest > CHECK_POLE, "a span {shortest} long");
        assert!(
            !uv.has_internal_pole(&k, CHECK_POLE).unwrap(),
            "{:?}",
            uv.knots(None)
        );
    }

    /// The control for the test above: knots 1.6e-2 from the joint crossings, far more
    /// than a pole, are pieces of their own, and the curve is exact.
    #[test]
    fn a_joint_well_clear_of_a_knot_is_a_break() {
        let k = Kernel::default();
        let (near_s, near_c, near) = exact(&k, 1e-8, 0.5);
        let (s, c, uv) = exact(&k, 1e-3, 0.5);
        let gap = lift_gap(&k, &s, &c, &uv).max(lift_gap(&k, &near_s, &near_c, &near));
        assert!(gap < EXACT_GAP, "{gap} off the curve");
        let spans = |c: &BSplineCurve| c.knots(None).unwrap().0.len() - 1;
        // the three knots and three joint crossings, against the knots alone
        assert_eq!((spans(&uv), spans(&near)), (7, 4), "{:?}", uv.knots(None));
    }

    /// A constant curve inside one circle segment, away from seams and segment joints.
    fn degree_zero_curve() -> Curve {
        let n = NurbCurve::new(vec![CPoint::new(12.8, 9.6, 10.0, 1.0)], 0, vec![0.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(n, 3, false))
    }

    #[test]
    fn degree_zero_exact_uv_pieces_are_ineligible() {
        let k = Kernel::default();
        let (s, domain) = cylinder(&k);
        let curve = degree_zero_curve();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        assert!(exact_uv_curve(&k, &s, &domain, &curve, &interval)
            .unwrap()
            .is_none());
    }

    #[test]
    fn degree_zero_public_drop_keeps_the_normal_refusal() {
        use crate::geom::solution_array::{ObjectKind, SolutionObject};
        #[derive(Clone, Copy, PartialEq)]
        struct Obj;
        impl SolutionObject for Obj {
            fn kind(&self) -> ObjectKind {
                ObjectKind::Curve
            }
        }
        let k = Kernel::default();
        let (s, domain) = cylinder(&k);
        let curve = degree_zero_curve();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let out = s.drop_curve_base::<Obj>(&k, &domain, &curve, &interval, 1e-6, false, None);
        assert_eq!(
            out.as_ref().err().and_then(SolidError::sm_status),
            Some(crate::error::SM_ERR_NULL_POINTER)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
