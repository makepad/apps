
    use super::*;

    fn v(p: [f64; 3]) -> Vec3 {
        Vec3::new(p[0], p[1], p[2])
    }

    fn line(p: [f64; 3], q: [f64; 3]) -> Curve {
        Curve::from(BSplineCurve::create_line_segment(3, v(p), v(q)).unwrap())
    }

    /// A Bézier curve on [0, 1] through `points`, rational with `weights`.
    fn bezier(points: &[[f64; 3]], weights: Option<&[f64]>) -> Curve {
        let control: Vec<Vec3> = points.iter().map(|&p| v(p)).collect();
        let n = control.len() - 1;
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: n,
                control_points: &control,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[n + 1, n + 1],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights,
                trim: None,
            })
            .unwrap(),
        )
    }

    fn end(curve: &Curve, end: End, contact: Contact, shape: f64) -> BlendEnd<'_> {
        BlendEnd {
            curve,
            end,
            contact,
            shape,
        }
    }

    /// The curvature `|c' x c''| / |c'|^3` of `curve` at `t`.
    fn curvature(k: &Kernel, curve: &Curve, t: f64, from_left: bool) -> f64 {
        let d = curve.evaluate(k, t, 2, from_left, false).unwrap();
        let s = d[1].length();
        d[1].cross(d[2]).length() / (s * s * s)
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-12
    }

    /// Two lines, the first ending at (10, 0, 0) along +x, the second starting at (20, 5, 0)
    /// along +x: the blend at G0, G1 and G2 is of degree 1, 3 and 5, its ends on the lines' and
    /// its continuity measured at least the contact asked at both ends.
    #[test]
    fn two_lines_at_g0_g1_and_g2() {
        let k = Kernel::default();
        let a = line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
        let b = line([20.0, 5.0, 0.0], [30.0, 5.0, 0.0]);
        let chord = v([10.0, 5.0, 0.0]).length();
        for contact in [Contact::G0, Contact::G1, Contact::G2] {
            let r = blend_curve(
                &k,
                &end(&a, End::End, contact, 0.3),
                &end(&b, End::Start, contact, 0.3),
            )
            .unwrap();
            let order = contact.order();
            assert_eq!(r.degree, 2 * order + 1, "{contact:?}");
            assert_eq!(r.control_points.len(), r.degree + 1);
            for m in r.measured {
                assert!(reached(m) >= Some(order), "{contact:?}: {m:?}");
            }
            let first = r.control_points[0];
            let last = r.control_points[r.degree];
            assert!(close(first, v([10.0, 0.0, 0.0])) && close(last, v([20.0, 5.0, 0.0])));
            if order >= 1 {
                // the inner points on each line's tangent, 0.3 of the chord from the end
                let p1 = r.control_points[1];
                let q1 = r.control_points[r.degree - 1];
                assert!(close(p1, v([10.0 + 0.3 * chord, 0.0, 0.0])), "{p1:?}");
                assert!(close(q1, v([20.0 - 0.3 * chord, 5.0, 0.0])), "{q1:?}");
            }
            if order == 2 {
                // a line has no curvature: the second points stay on the tangents
                assert!(r.control_points[2].y.abs() < 1e-12);
                assert!((r.control_points[r.degree - 2].y - 5.0).abs() < 1e-12);
                assert!(curvature(&k, &r.curve, 0.0, false) < 1e-12);
                assert!(curvature(&k, &r.curve, 1.0, true) < 1e-12);
            }
        }
    }

    /// A quarter circle of radius 10 (curvature 1/10) ending at (0, 10, 0) along -x, to a line
    /// starting at (-10, 14, 0) along -x: met at G2 the blend's curvature at its start is the
    /// circle's, its curvature vector pointing the same way (towards the centre).
    #[test]
    fn a_circle_arc_to_a_line_at_g2() {
        let k = Kernel::default();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = bezier(
            &[[10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]],
            Some(&[1.0, w, 1.0]),
        );
        assert!((curvature(&k, &arc, 1.0, true) - 0.1).abs() < 1e-12);
        let b = line([-10.0, 14.0, 0.0], [-20.0, 14.0, 0.0]);
        let r = blend_curve(
            &k,
            &end(&arc, End::End, Contact::G2, 0.4),
            &end(&b, End::Start, Contact::G1, 0.4),
        )
        .unwrap();
        assert_eq!(r.degree, 4);
        assert!(reached(r.measured[0]) >= Some(2), "{:?}", r.measured);
        assert!(reached(r.measured[1]) >= Some(1), "{:?}", r.measured);
        let kappa = curvature(&k, &r.curve, 0.0, false);
        assert!((kappa - 0.1).abs() < 1e-9, "{kappa}");
        // the curvature vector c' x c'' x c' points down (-y), towards the circle's centre
        let d = r.curve.evaluate(&k, 0.0, 2, false, false).unwrap();
        assert!(d[1].cross(d[2]).cross(d[1]).y < 0.0);
        assert!(close(r.control_points[0], v([0.0, 10.0, 0.0])));
    }

    /// A larger shape factor sets the inner control points farther along the tangents.
    #[test]
    fn a_larger_shape_factor_pushes_the_inner_points_out() {
        let k = Kernel::default();
        let a = line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
        let b = line([20.0, 5.0, 0.0], [20.0, 15.0, 0.0]);
        for contact in [Contact::G1, Contact::G2] {
            let mut last: Option<(f64, f64, f64)> = None;
            for shape in [0.1, 0.25, 0.5, 1.0] {
                let r = blend_curve(
                    &k,
                    &end(&a, End::End, contact, shape),
                    &end(&b, End::Start, contact, shape),
                )
                .unwrap();
                let pts = &r.control_points;
                let from_a = pts[1].distance(pts[0]);
                let from_b = pts[r.degree - 1].distance(pts[r.degree]);
                // at G2 the second point too, 2 h along the first line (no curvature)
                let second = pts[2].distance(pts[0]);
                if let Some((fa, fb, s2)) = last {
                    let further = contact == Contact::G1 || second > s2;
                    assert!(from_a > fa && from_b > fb && further, "{contact:?} {shape}");
                }
                last = Some((from_a, from_b, second));
            }
        }
    }

    /// A zero-length tangent at an end met at G1 is refused (at G0 the end is enough), and so
    /// are coincident ends, a shape factor that is not positive and a start curve with no end.
    #[test]
    fn degenerate_asks_are_refused() {
        let k = Kernel::default();
        // a quadratic whose first two control points coincide: no tangent at its start
        let stub = bezier(&[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], None);
        let b = line([20.0, 5.0, 0.0], [30.0, 5.0, 0.0]);
        let to = end(&b, End::Start, Contact::G1, 0.3);
        let refused = |r: Result<BlendCurve>| matches!(r, Err(SolidError::InvalidInput { .. }));
        assert!(refused(blend_curve(
            &k,
            &end(&stub, End::Start, Contact::G1, 0.3),
            &to
        )));
        assert!(refused(blend_curve(
            &k,
            &end(&stub, End::Start, Contact::G2, 0.3),
            &to
        )));
        assert!(blend_curve(&k, &end(&stub, End::Start, Contact::G0, 0.3), &to).is_ok());
        // the second line starts where the first ends
        let a = line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
        let touching = line([10.0, 0.0, 0.0], [20.0, 5.0, 0.0]);
        assert!(refused(blend_curve(
            &k,
            &end(&a, End::End, Contact::G1, 0.3),
            &end(&touching, End::Start, Contact::G1, 0.3)
        )));
        for shape in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(refused(blend_curve(
                &k,
                &end(&a, End::End, Contact::G1, shape),
                &to
            )));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
