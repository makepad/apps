
    use super::*;
    use crate::curve::ellipse::Ellipse;
    use crate::curve::hyperbola::Hyperbola;
    use crate::curve::line::Line;
    use crate::curve::parabola::Parabola;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::det;
    use crate::math::Vec3;
    use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};

    /// The edge tolerance of the cases (a usual STEP distance uncertainty).
    const TOL: f64 = 1e-6;

    fn k() -> Kernel {
        Kernel::default()
    }

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn pair(start: Point3, end: Point3) -> EdgeVertices {
        EdgeVertices::Pair { start, end }
    }

    /// `a` equals the closed form `b` to rounding.
    #[track_caller]
    fn assert_close(a: f64, b: f64) {
        assert!(
            (a - b).abs() <= 1e-12 * (1.0 + b.abs()),
            "{a} is not {b} (difference {})",
            a - b
        );
    }

    #[track_caller]
    fn assert_edge(e: &StepEdgeInterval, start: f64, end: f64, with_curve: bool) {
        assert_close(e.start, start);
        assert_close(e.end, end);
        assert_eq!(e.with_curve, with_curve, "{e:?}");
        assert!(!e.sense_mismatch, "{e:?}");
        assert!(e.start_gap <= 1e-12 && e.end_gap <= 1e-12, "{e:?}");
    }

    /// The point at `deg` degrees on the circle of radius `r` about the origin in XY.
    fn on_circle(r: f64, deg: f64) -> Point3 {
        let a = deg.to_radians();
        p(r * det::cos(a), r * det::sin(a), 0.0)
    }

    fn circle(k: &Kernel, r: f64) -> Curve {
        Curve::from(
            Ellipse::create_canonical_circle(k, &Axis2Placement::IDENTITY, r, None, None).unwrap(),
        )
    }

    /// A spline of `degree` through `points` with unique `knots` of multiplicities
    /// `mults`.
    fn spline(degree: usize, points: &[Point3], knots: &[f64], mults: &[usize]) -> Curve {
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree,
                control_points: points,
                form: BSplineCurveForm::PolylineForm,
                knot_multiplicities: mults,
                knots,
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// The closed degree-1 spline around the square (0,0)-(4,0)-(4,4)-(0,4), knots
    /// 0..4 (one per side), its seam at the origin.
    fn square(k: &Kernel) -> Curve {
        let c = spline(
            1,
            &[
                p(0.0, 0.0, 0.0),
                p(4.0, 0.0, 0.0),
                p(4.0, 4.0, 0.0),
                p(0.0, 4.0, 0.0),
                p(0.0, 0.0, 0.0),
            ],
            &[0.0, 1.0, 2.0, 3.0, 4.0],
            &[2, 1, 1, 1, 2],
        );
        assert!(c.is_closed(k, &c.natural_interval(), TOL).unwrap());
        c
    }

    /// Circle r = 2, (2,0,0) to (0,2,0): with the sense the quarter 0..90 degrees;
    /// against it the three quarters from 0 down to -270 (the same point as 90).
    #[test]
    fn arc_of_a_circle_with_and_against_the_sense() {
        let k = k();
        let c = circle(&k, 2.0);
        let v = pair(p(2.0, 0.0, 0.0), p(0.0, 2.0, 0.0));
        let e = edge_interval(&k, &c, v, true, TOL).unwrap();
        assert_edge(&e, 0.0, 90.0, true);
        assert_close(e.interval().min(), 0.0);
        assert_close(e.interval().max(), 90.0);
        let e = edge_interval(&k, &c, v, false, TOL).unwrap();
        assert_edge(&e, 0.0, -270.0, false);
        assert_close(e.interval().min(), -270.0);
        assert_close(e.interval().max(), 0.0);
    }

    /// One vertex on a circle: a full turn from it, up with the sense and down
    /// against it. From 90 degrees with the sense the turn would end at 450, beyond
    /// the kernel's angular limit of 360, so it is the same turn one period lower.
    #[test]
    fn a_full_circle_from_one_vertex() {
        let k = k();
        let c = circle(&k, 2.0);
        let v = EdgeVertices::Single(p(2.0, 0.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            0.0,
            360.0,
            true,
        );
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            0.0,
            -360.0,
            false,
        );
        let v = EdgeVertices::Single(p(0.0, 2.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            -270.0,
            90.0,
            true,
        );
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            90.0,
            -270.0,
            false,
        );
    }

    /// Two vertices at one point on a circle are a full turn too (the edge cannot be
    /// empty).
    #[test]
    fn two_vertices_at_one_point_of_a_circle_are_a_full_turn() {
        let k = k();
        let c = circle(&k, 2.0);
        let v = pair(p(2.0, 0.0, 0.0), p(2.0, 0.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            0.0,
            360.0,
            true,
        );
    }

    /// An arc over the seam, 300 to 60 degrees: with the sense it is unwound across
    /// 0 (-60..60, the same points as 300..420); against it runs from 300 down to 60.
    #[test]
    fn an_arc_over_the_seam() {
        let k = k();
        let c = circle(&k, 2.0);
        let v = pair(on_circle(2.0, 300.0), on_circle(2.0, 60.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            -60.0,
            60.0,
            true,
        );
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            300.0,
            60.0,
            false,
        );
    }

    /// Ellipse with semi axes 3 and 1: the STEP angle t of `(3 cos t, sin t)`, not the
    /// polar angle of the point.
    #[test]
    fn an_ellipse_by_its_step_angle() {
        let k = k();
        let c = Curve::from(
            Ellipse::create_canonical(&k, &Axis2Placement::IDENTITY, 3.0, 1.0, None, None).unwrap(),
        );
        let t = 45f64.to_radians();
        let v = pair(p(3.0 * det::cos(t), det::sin(t), 0.0), p(-3.0, 0.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            45.0,
            180.0,
            true,
        );
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            45.0,
            -180.0,
            false,
        );
    }

    /// A line `(0,0,0) + t * 2 * (1,0,0)` (magnitude 2): the points x = 1 and x = 5
    /// are t = 0.5 and 2.5. The order of the vertices decides the direction.
    #[test]
    fn a_line_with_magnitude_two() {
        let k = k();
        let c = Curve::from(Line::infinite(
            p(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            3,
            false,
        ));
        let (a, b) = (p(1.0, 0.0, 0.0), p(5.0, 0.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, pair(a, b), true, TOL).unwrap(),
            0.5,
            2.5,
            true,
        );
        assert_edge(
            &edge_interval(&k, &c, pair(b, a), false, TOL).unwrap(),
            2.5,
            0.5,
            false,
        );
        // same_sense against the vertices' order: the order decides, the mismatch is shown
        let e = edge_interval(&k, &c, pair(a, b), false, TOL).unwrap();
        assert_close(e.start, 0.5);
        assert_close(e.end, 2.5);
        assert!(e.with_curve && e.sense_mismatch, "{e:?}");
    }

    /// Parabola `F (t^2, 2t)` with F = 1: (1,-2,0) is t = -1 and (2.25,3,0) is t = 1.5.
    #[test]
    fn a_parabola() {
        let k = k();
        let c = Curve::from(Parabola::create_canonical(&Axis2Placement::IDENTITY, 1.0));
        let v = pair(p(1.0, -2.0, 0.0), p(2.25, 3.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            -1.0,
            1.5,
            true,
        );
    }

    /// Hyperbola `(2 cosh t, sinh t)`: from t = 0.5 back to t = -1.
    #[test]
    fn a_hyperbola() {
        let k = k();
        let c = Curve::from(Hyperbola::new(
            p(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent1d::from_min_max(-5.0, 5.0),
            2.0,
            1.0,
            3,
        ));
        let at = |t: f64| p(2.0 * det::cosh(t), det::sinh(t), 0.0);
        let v = pair(at(0.5), at(-1.0));
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            0.5,
            -1.0,
            false,
        );
    }

    /// The degree-1 spline (0,0,0)-(4,0,0) over [0, 1]: (1,0,0) is t = 0.25.
    #[test]
    fn a_degree_one_spline() {
        let k = k();
        let c = spline(
            1,
            &[p(0.0, 0.0, 0.0), p(4.0, 0.0, 0.0)],
            &[0.0, 1.0],
            &[2, 2],
        );
        let v = pair(p(1.0, 0.0, 0.0), p(4.0, 0.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, true, TOL).unwrap(),
            0.25,
            1.0,
            true,
        );
        let v = pair(p(4.0, 0.0, 0.0), p(1.0, 0.0, 0.0));
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            1.0,
            0.25,
            false,
        );
    }

    /// The closed square spline with a vertex on its seam (the origin, t = 0 and
    /// t = 4) and one at (4,4,0) (t = 2): the sense picks which end of the seam the
    /// edge takes.
    #[test]
    fn a_closed_spline_with_a_vertex_on_its_seam() {
        let k = k();
        let c = square(&k);
        let (seam, mid) = (p(0.0, 0.0, 0.0), p(4.0, 4.0, 0.0));
        // seam to mid with the sense: the first half
        assert_edge(
            &edge_interval(&k, &c, pair(seam, mid), true, TOL).unwrap(),
            0.0,
            2.0,
            true,
        );
        // seam to mid against the sense: from the seam's far end down to mid
        assert_edge(
            &edge_interval(&k, &c, pair(seam, mid), false, TOL).unwrap(),
            4.0,
            2.0,
            false,
        );
        // mid to seam with the sense: on to the seam's far end
        assert_edge(
            &edge_interval(&k, &c, pair(mid, seam), true, TOL).unwrap(),
            2.0,
            4.0,
            true,
        );
        // mid to seam against the sense: down to the seam's near end
        assert_edge(
            &edge_interval(&k, &c, pair(mid, seam), false, TOL).unwrap(),
            2.0,
            0.0,
            false,
        );
        // one vertex on the seam: the whole curve, either way
        let one = EdgeVertices::Single(seam);
        assert_edge(
            &edge_interval(&k, &c, one, true, TOL).unwrap(),
            0.0,
            4.0,
            true,
        );
        assert_edge(
            &edge_interval(&k, &c, one, false, TOL).unwrap(),
            4.0,
            0.0,
            false,
        );
    }

    /// A full turn of a closed spline from a vertex off its seam, and an edge across
    /// the seam, have no single interval on the curve: refused (restarting the spline
    /// at the vertex is a separate construction).
    #[test]
    fn a_closed_spline_across_its_seam_is_refused() {
        let k = k();
        let c = square(&k);
        let mid = p(4.0, 4.0, 0.0);
        let err = edge_interval(&k, &c, EdgeVertices::Single(mid), true, TOL).unwrap_err();
        assert!(
            matches!(err, SolidError::Unsupported { operation: OP, .. }),
            "{err:?}"
        );
        let v = pair(p(4.0, 2.0, 0.0), p(2.0, 0.0, 0.0));
        let err = edge_interval(&k, &c, v, true, TOL).unwrap_err();
        assert!(
            matches!(err, SolidError::Unsupported { operation: OP, .. }),
            "{err:?}"
        );
        // the same vertices against the sense are the edge from t = 1.5 down to 0.5
        assert_edge(
            &edge_interval(&k, &c, v, false, TOL).unwrap(),
            1.5,
            0.5,
            false,
        );
    }

    /// A vertex off its curve takes the parameter of the curve's STEP inversion of it
    /// (on a circle the angle of its projection into the plane, scaled to the radius),
    /// and its distance to that curve point is reported: (3,0,0) and (0,2,1) are each
    /// 1 from the circle of radius 2.
    #[test]
    fn a_vertex_off_its_curve_reports_its_gap() {
        let k = k();
        let c = circle(&k, 2.0);
        let v = pair(p(3.0, 0.0, 0.0), p(0.0, 2.0, 1.0));
        let e = edge_interval(&k, &c, v, true, TOL).unwrap();
        assert_close(e.start, 0.0);
        assert_close(e.end, 90.0);
        assert_close(e.start_gap, 1.0);
        assert_close(e.end_gap, 1.0);
    }

    /// One vertex on an open curve, two vertices at one point of it, and a bad
    /// tolerance are refused.
    #[test]
    fn invalid_edges_are_refused() {
        let k = k();
        let line = Curve::from(Line::infinite(
            p(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
            false,
        ));
        let invalid = |r: Result<StepEdgeInterval>| {
            assert!(
                matches!(r, Err(SolidError::InvalidInput { operation: OP, .. })),
                "{r:?}"
            );
        };
        let a = p(1.0, 0.0, 0.0);
        invalid(edge_interval(&k, &line, EdgeVertices::Single(a), true, TOL));
        invalid(edge_interval(&k, &line, pair(a, a), true, TOL));
        invalid(edge_interval(
            &k,
            &line,
            pair(a, p(2.0, 0.0, 0.0)),
            true,
            -1.0,
        ));
        invalid(edge_interval(
            &k,
            &line,
            pair(a, p(2.0, 0.0, 0.0)),
            true,
            f64::NAN,
        ));
        invalid(edge_interval(
            &k,
            &line,
            pair(a, p(f64::NAN, 0.0, 0.0)),
            true,
            TOL,
        ));
    }

    /// The result is the same on every call (no state is kept between them).
    #[test]
    fn deterministic() {
        let k = k();
        let c = square(&k);
        let v = pair(p(0.0, 0.0, 0.0), p(4.0, 4.0, 0.0));
        let a = edge_interval(&k, &c, v, false, TOL).unwrap();
        let b = edge_interval(&k, &c, v, false, TOL).unwrap();
        assert_eq!(a.start.to_bits(), b.start.to_bits());
        assert_eq!(a.end.to_bits(), b.end.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
