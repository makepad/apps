
    use super::{
        constant_trim_coordinates, leaves_off_e, rolled_rail_turns_back, tangent_leaving,
        turns_back, Cylinder, TurnedBack,
    };
    use crate::blend::fillet_solver::p1::test_manifold_tangent_rollover;
    use crate::boolean::api_brep::boolean_union;
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::kernel::Kernel;
    use crate::math::det;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_curves::create_line_segment;
    use crate::sweep::api_brep::create_linear_sweep;
    use crate::topology::{edge, Brep, EdgeId, VertexId};

    #[test]
    fn recognition_error_falls_back_to_tangent_and_round_builds() {
        use crate::blend::fillet_executive::api::fillet_edges;
        use crate::error::SolidError;
        use crate::surface::extend::Continuity;

        let recognised = super::optional_cylinder_proof(Err(SolidError::invalid_input(
            "recognition test",
            "injected recognition failure",
        )))
        .unwrap();
        assert!(!recognised);
        let extension = if recognised {
            Continuity::Natural
        } else {
            Continuity::Tangent
        };
        assert_eq!(extension, Continuity::Tangent);
        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        // Keep the original supports and their curve associations intact. The
        // executive owns temporary end-face extensions; replacing the body's
        // surfaces here would leave its intersection curves on orphan supports.
        // A plane is not a cylinder, so this box's end walls take exactly the
        // Tangent continuation selected above after the injected proof error.
        for face in body.face_list() {
            let surface = body.face(*face).unwrap().surface.as_ref().unwrap();
            assert!(!super::cylindrical_end_wall(&k, surface).unwrap());
        }
        let edge = body.edge_list()[0];
        fillet_edges(&mut k, &mut body, &[edge], 1.0, 1, 1, 1.0).unwrap();
        crate::topology::integrity::check(&body).unwrap();
        assert!(crate::topology::brep::p2::is_manifold_solid(&body).unwrap());
        for error in [
            SolidError::cancelled("recognition test"),
            SolidError::OutOfFuel {
                operation: "recognition test",
                spent: 1,
                limit: 1,
            },
        ] {
            assert!(super::optional_cylinder_proof(Err(error))
                .unwrap_err()
                .is_cancelled());
        }
    }

    #[test]
    fn a_sloped_trim_does_not_become_constant_when_its_endpoints_round() {
        let origin = Point3::new(0.0, 1.0, 0.0);
        let horizontal = Line::infinite(origin, Vec3::X, 2, false);
        let sloped = Line::infinite(origin, Vec3::new(1.0, -f64::EPSILON / 8.0, 0.0), 2, false);
        assert_eq!(sloped.evaluate_point(0.0).y, sloped.evaluate_point(1.0).y);
        assert_eq!(
            constant_trim_coordinates(&Curve::from(sloped)).unwrap(),
            (None, None)
        );
        assert_eq!(
            constant_trim_coordinates(&Curve::from(horizontal)).unwrap(),
            (None, Some(1.0))
        );
    }

    /// The prism `height` tall along z on the closed polygon `pts` (in z = 0).
    fn prism(k: &mut Kernel, pts: &[(f64, f64)], height: f64) -> Brep {
        let p = |i: usize| {
            let (x, y) = pts[i % pts.len()];
            Point3::new(x, y, 0.0)
        };
        let sides: Vec<Curve> = (0..pts.len())
            .map(|i| Curve::from(create_line_segment(p(i), p(i + 1)).unwrap()))
            .collect();
        let refs: Vec<Option<&Curve>> = sides.iter().map(Some).collect();
        create_linear_sweep(k, &refs, Vec3::new(0.0, 0.0, 1.0), height, true).unwrap()
    }

    /// The one vertex of `b` at `at`.
    fn vertex_at(b: &Brep, at: Point3) -> VertexId {
        let found: Vec<VertexId> = b
            .vertex_list()
            .iter()
            .copied()
            .filter(|&v| b.vertex(v).unwrap().point.distance(at) < 1e-9)
            .collect();
        assert_eq!(found.len(), 1, "vertices at {at:?}: {found:?}");
        found[0]
    }

    /// The one edge of `b` between the vertices `p` and `q`.
    fn edge_between(b: &Brep, p: VertexId, q: VertexId) -> EdgeId {
        let found: Vec<EdgeId> = b
            .edge_list()
            .iter()
            .copied()
            .filter(|&e| {
                let ends = (
                    edge::start_vertex(b, e).unwrap(),
                    edge::end_vertex(b, e).unwrap(),
                );
                ends == (Some(p), Some(q)) || ends == (Some(q), Some(p))
            })
            .collect();
        assert_eq!(found.len(), 1, "edges between {p:?} and {q:?}: {found:?}");
        found[0]
    }

    /// An arm 5 thick (`[-20, 0] x [-25, 5]` in plan) joined to a boss 20 tall whose wall X is
    /// the vertical plane through the line x = y = 0, at `crease_deg` to the arm's side wall S
    /// (x = 0) and turned convexly from it: in plan the boss is the strip `s w + t l`
    /// (s in [-15, 15], t in [0, 10]), `w = (sin c, cos c)`, `l` a quarter turn left of `w`.
    /// At V = (0, 0, 5) meet E (S and the arm's top P, arriving from (0, -25, 5) along +y), T
    /// (S and X, the vertical edge below V, a crease of c) and N (X and P, the boss's foot on
    /// the arm, leaving V along -w): N's tangent lies c from antiparallel to E's. #16027's
    /// taller boss, its foot tangent to S, with the tangency opened to a crease of c.
    fn arm_and_creased_boss(k: &mut Kernel, crease_deg: f64) -> Brep {
        let arm = prism(
            k,
            &[(-20.0, -25.0), (0.0, -25.0), (0.0, 5.0), (-20.0, 5.0)],
            5.0,
        );
        let c = crease_deg.to_radians();
        let (w, l) = ((det::sin(c), det::cos(c)), (-det::cos(c), det::sin(c)));
        let at = |s: f64, t: f64| (s * w.0 + t * l.0, s * w.1 + t * l.1);
        let boss = prism(
            k,
            &[
                at(-15.0, 0.0),
                at(15.0, 0.0),
                at(15.0, 10.0),
                at(-15.0, 10.0),
            ],
            20.0,
        );
        boolean_union(k, arm, boss).unwrap()
    }

    /// #16354's 45 degree turn-back band, old to new, on a body: a round rolled from S over T
    /// onto X, its corner at (0, -25, 5) and its side edge E ([`arm_and_creased_boss`]). T
    /// counts as smooth (the tolerance, 1.45 rad, lies above every crease here; E and N do
    /// not), so whether the rolled rail turns back at V is decided by N's tangent against E's.
    /// At a crease of 30 degrees it does: `TurnedBack` at V, along N, on X. At 60 and 80
    /// degrees N lies past 45 degrees from antiparallel but still at a negative dot product
    /// (before #16354 both were turned back, the same `TurnedBack`); it does not, and the
    /// vertex keeps the type it had before #16027.
    #[test]
    fn a_rolled_rail_turns_back_only_within_45_degrees_of_antiparallel() {
        let tol = 1.45;
        for (crease_deg, turned) in [(30.0, true), (60.0, false), (80.0, false)] {
            let mut k = Kernel::default();
            let mut b = arm_and_creased_boss(&mut k, crease_deg);
            let c = f64::to_radians(crease_deg);
            let corner = vertex_at(&b, Point3::new(0.0, -25.0, 5.0));
            let far = vertex_at(&b, Point3::new(0.0, 0.0, 5.0));
            let foot = vertex_at(
                &b,
                Point3::new(-15.0 * det::sin(c), -15.0 * det::cos(c), 5.0),
            );
            let below = vertex_at(&b, Point3::new(0.0, 0.0, 0.0));
            let e = edge_between(&b, corner, far);
            let n = edge_between(&b, far, foot);
            let t = edge_between(&b, far, below);
            // V holds just E, N and T; T is smooth within the tolerance, E and N are not
            let mut at_far = crate::topology::vertex::edges(&b, far, None).unwrap();
            at_far.sort();
            let mut want = vec![e, n, t];
            want.sort();
            assert_eq!(at_far, want, "crease {crease_deg}");
            for (x, smooth) in [(t, true), (e, false), (n, false)] {
                assert_eq!(
                    test_manifold_tangent_rollover(&k, &mut b, x, tol)
                        .unwrap()
                        .0,
                    smooth,
                    "crease {crease_deg}: {x:?}"
                );
            }
            // S: T's face that E shares; X: T's other face, which N lies on too
            let e_faces = edge::faces(&b, e, None).unwrap();
            let t_faces = edge::faces(&b, t, None).unwrap();
            let s = *t_faces.iter().find(|f| e_faces.contains(f)).unwrap();
            let x = *t_faces.iter().find(|&&f| f != s).unwrap();
            assert!(edge::faces(&b, n, None).unwrap().contains(&x));
            // N's tangent leaving V lies the crease from antiparallel to E's arriving there,
            // at a negative dot product (the test before #16354)
            let te = if edge::end_vertex(&b, e).unwrap() == Some(far) {
                crate::topology::vertex::edge_end_tangent(&k, &b, e, false).unwrap()
            } else {
                -crate::topology::vertex::edge_end_tangent(&k, &b, e, true).unwrap()
            };
            let tn = tangent_leaving(&k, &b, n, far).unwrap().unwrap();
            let off = det::acos(-te.dot(tn) / (te.length() * tn.length()));
            assert!((off - c).abs() < 1e-9, "crease {crease_deg}: {off}");
            assert!(te.dot(tn) < 0.0, "crease {crease_deg}");
            let side = edge::edgeuses(&b, e, None, None).unwrap()[0];
            let got = rolled_rail_turns_back(&k, &mut b, side, corner, x, tol).unwrap();
            let expected = turned.then_some(TurnedBack {
                far,
                edge: n,
                face: x,
            });
            assert_eq!(got, expected, "crease {crease_deg}");
        }
    }

    /// The turn-back test takes N's tangent within 45 degrees of E's reversed, and nothing
    /// short of it: a tangent merely past square to E (a negative dot product, the old test) is
    /// not turned back. Zero vectors and NaN are not either.
    #[test]
    fn turning_back_needs_to_be_nearer_antiparallel_than_square() {
        let te = Vec3::new(2.0, 0.0, 0.0);
        let at = |deg: f64| {
            let t = deg.to_radians();
            Vec3::new(-3.0 * det::cos(t), 3.0 * det::sin(t), 0.0)
        };
        // straight back, and either side of 45 degrees
        assert!(turns_back(te, at(0.0)));
        assert!(turns_back(te, at(44.9)));
        assert!(!turns_back(te, at(45.1)));
        // a tangent only past square (dot < 0): the old test took it
        assert!(te.dot(at(80.0)) < 0.0);
        assert!(!turns_back(te, at(80.0)));
        // along E, square to it, zero and NaN
        assert!(!turns_back(te, -at(0.0)));
        assert!(!turns_back(te, at(90.0)));
        assert!(!turns_back(te, Vec3::new(0.0, 0.0, 0.0)));
        assert!(!turns_back(Vec3::new(0.0, 0.0, 0.0), at(0.0)));
        let nan = Vec3::new(f64::NAN, f64::NAN, f64::NAN);
        assert!(!turns_back(te, nan));
        assert!(!turns_back(nan, at(0.0)));
    }

    /// Leaving off E is the counterpart: N's tangent more than 45 degrees from E's own, turned
    /// back, square or between, and nothing within 45 degrees of running on along E. Every
    /// turned-back tangent leaves off E. Zero vectors and NaN do not.
    #[test]
    fn leaving_off_e_needs_to_be_farther_than_45_degrees_from_running_on() {
        let te = Vec3::new(2.0, 0.0, 0.0);
        let at = |deg: f64| {
            let t = deg.to_radians();
            Vec3::new(3.0 * det::cos(t), 3.0 * det::sin(t), 0.0)
        };
        // along E, and either side of 45 degrees from it
        assert!(!leaves_off_e(te, at(0.0)));
        assert!(!leaves_off_e(te, at(44.9)));
        assert!(leaves_off_e(te, at(45.1)));
        // square, past square, straight back
        assert!(leaves_off_e(te, at(90.0)));
        assert!(leaves_off_e(te, at(120.0)));
        assert!(leaves_off_e(te, at(180.0)));
        for deg in [135.1, 150.0, 180.0] {
            assert!(turns_back(te, at(deg)) && leaves_off_e(te, at(deg)));
        }
        assert!(!leaves_off_e(te, Vec3::new(0.0, 0.0, 0.0)));
        assert!(!leaves_off_e(Vec3::new(0.0, 0.0, 0.0), at(90.0)));
        let nan = Vec3::new(f64::NAN, f64::NAN, f64::NAN);
        assert!(!leaves_off_e(te, nan));
        assert!(!leaves_off_e(nan, at(90.0)));
    }

    /// A cylinder holds a segment only when every point of it lies within the tolerance: a
    /// ruling on it or off it inside the tolerance, and a short chord whose middle stays
    /// inside it, do. A chord with its ends and midpoint within the tolerance but farther off
    /// between them does not (the unit cylinder along z: W on it, R and the midpoint 0.01 off,
    /// more than 0.0104 off at five-twelfths), nor a ruling just past the tolerance, nor NaN.
    /// A fitted edge tangent to the segment's line at W. The control points of the span at W are
    /// `(0, 0)`, `(0.473, -8.7e-5)`, `(1.231, 0.039)`, `(2.328, 0.25)` along and across: the second
    /// lies 8.7e-5 past the line, and the curve itself, `h = -2.61e-4 t + 0.1175 t^2 + ...`, at most
    /// `(2.61e-4)^2 / (4 * 0.1175) = 1.45e-7`. So it keeps to the side it rises on within 1e-5 and
    /// not within 1e-8, and never to the other. A net 1e-6 off the line keeps to both.
    #[test]
    fn a_fitted_edge_tangent_at_w_keeps_to_the_side_its_curve_is_on() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;

        let edge = |h: [f64; 4]| {
            let points = [0.0, 0.473, 1.231, 2.328]
                .iter()
                .zip(h)
                .map(|(&a, h)| CPoint::new(a, h, 0.0, 1.0))
                .collect();
            let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
            NurbCurve::new(points, 3, knots).expect("curve")
        };
        let keeps = |curve: &NurbCurve, tol: f64, side: f64| {
            let frame = super::SegmentFrame {
                w: Point3::new(0.0, 0.0, 0.0),
                along: Vec3::new(1.0, 0.0, 0.0),
                across: Vec3::new(0.0, 1.0, 0.0),
                length: 0.01,
                tol,
            };
            super::keeps_to_side(curve, 0.0, 1.0, &frame, side).expect("proof")
        };
        let rising = edge([0.0, -8.7e-5, 0.039, 0.25]);
        assert!(keeps(&rising, 1e-5, 1.0));
        assert!(!keeps(&rising, 1e-8, 1.0));
        assert!(!keeps(&rising, 1e-5, -1.0));
        let along = edge([0.0, 1e-6, -1e-6, 0.0]);
        assert!(keeps(&along, 1e-5, 1.0) && keeps(&along, 1e-5, -1.0));
    }

    #[test]
    fn a_cylinder_holds_a_segment_only_within_the_tolerance_all_along_it() {
        let cylinder = Cylinder {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 1.0,
        };
        let tol = 0.010_001;
        let at = |radius: f64, deg: f64, z: f64| {
            let t = deg.to_radians();
            Point3::new(radius * det::cos(t), radius * det::sin(t), z)
        };
        // rulings, on it and either side of it inside the tolerance, and just past it
        let w = at(1.0, 0.0, 0.0);
        assert!(cylinder.holds_segment(w, at(1.0, 0.0, 5.0), tol));
        assert!(cylinder.holds_segment(at(1.009, 30.0, -2.0), at(1.009, 30.0, 3.0), tol));
        assert!(cylinder.holds_segment(at(0.991, 30.0, 3.0), at(0.991, 30.0, -2.0), tol));
        assert!(!cylinder.holds_segment(at(1.0101, 30.0, -2.0), at(1.0101, 30.0, 3.0), tol));
        assert!(!cylinder.holds_segment(at(0.9899, 30.0, -2.0), at(0.9899, 30.0, 3.0), tol));
        // a chord whose ends lie 0.005 out and its middle 0.004 in
        let half = det::acos(0.996_f64 / 1.005).to_degrees();
        assert!(cylinder.holds_segment(at(1.005, -half, 0.0), at(1.005, half, 1.0), tol));
        // the chord on it at W, its ends and midpoint within the tolerance, not between them
        let r = Point3::new(0.950_15, 0.117_314_977_5_f64.sqrt(), 0.0);
        let off = |p: Point3| (det::hypot(p.x, p.y) - 1.0).abs();
        assert!(off(r) <= tol && off(w + (r - w) * 0.5) <= tol);
        assert!(off(w + (r - w) * (5.0 / 12.0)) > 0.0104);
        assert!(!cylinder.holds_segment(w, r, tol));
        assert!(!cylinder.holds_segment(r, w, tol));
        // NaN
        assert!(!cylinder.holds_segment(w, Point3::new(f64::NAN, 0.0, 0.0), tol));
        assert!(!cylinder.holds_segment(Point3::new(f64::NAN, 0.0, 0.0), w, tol));
    }

    /// E and N at a T tangent only within the tolerance: P = z = 0 meets S (normal at `phi`
    /// from P's) along E, and X along N, turned back. X's normal is `delta` off S's in the
    /// direction at `theta` from the one square to the nP, nS plane, towards the one in that
    /// plane (which tilts it towards or away from nP).
    fn tolerance_tangent(phi: f64, delta: f64, theta: f64) -> (Vec3, Vec3) {
        let n_p = Vec3::new(0.0, 0.0, 1.0);
        let n_s = Vec3::new(det::sin(phi), 0.0, det::cos(phi));
        let square = Vec3::new(0.0, 1.0, 0.0);
        let in_plane = Vec3::new(det::cos(phi), 0.0, -det::sin(phi));
        let off = square * det::cos(theta) + in_plane * det::sin(theta);
        let n_x = n_s * det::cos(delta) + off * det::sin(delta);
        (n_p.cross(n_s), -n_p.cross(n_x))
    }

    /// `sin phi / (tan delta sqrt(1 + cos² phi))`: at least 1 where every offset direction
    /// keeps N within 45 degrees of antiparallel (the worst case's closed form).
    fn margin(phi: f64, delta: f64) -> f64 {
        det::sin(phi) / (det::tan(delta) * (1.0 + det::cos(phi) * det::cos(phi)).sqrt())
    }

    /// The offset directions swept: 720 about S's normal.
    fn thetas() -> impl Iterator<Item = f64> {
        (0..720).map(|i| f64::from(i) * std::f64::consts::TAU / 720.0)
    }

    /// The review's case: tangency tolerance 0.03, X's normal 0.02 off S's at the vertex, P
    /// meeting S at 20 degrees. N lies 0.058 off antiparallel, past the tolerance (so a test
    /// at the tolerance would fall back to the vertex type #16027 replaced), and is turned
    /// back. So is every tolerance-tangent T on the safe side of the bound
    /// `sin phi >= tan delta sqrt(1 + cos² phi)`, in every swept offset direction, and an
    /// exactly tangent one at any phi; the same geometry continuing (N reversed) is not.
    /// Just inside the bound some direction is not turned back: the old vertex type.
    #[test]
    fn a_t_tangent_only_within_tolerance_still_turns_back() {
        let (te, tn) = tolerance_tangent(20.0_f64.to_radians(), 0.02, 0.0);
        let off = det::acos(-te.dot(tn) / (te.length() * tn.length()));
        assert!(off > 0.03 && (off - 0.0585).abs() < 1e-3, "{off}");
        assert!(turns_back(te, tn));
        assert!(!turns_back(te, -tn));
        for delta in [0.0, 1e-6, 0.01, 0.03, 0.1] {
            for phi_deg in [1.0, 2.5, 5.0, 9.0, 20.0, 45.0, 90.0, 135.0, 175.0] {
                let phi = f64::to_radians(phi_deg);
                if margin(phi, delta) < 1.001 {
                    continue;
                }
                for theta in thetas() {
                    let (te, tn) = tolerance_tangent(phi, delta, theta);
                    assert!(
                        turns_back(te, tn),
                        "delta {delta}, phi {phi_deg}, theta {theta}"
                    );
                    assert!(
                        !turns_back(te, -tn),
                        "delta {delta}, phi {phi_deg}, theta {theta}"
                    );
                }
            }
        }
        // at the bound and just inside it (phi 2.43 degrees at delta 0.03)
        for delta in [0.03_f64, 0.1] {
            let bound = |m: f64| {
                // sin phi = m tan delta sqrt(1 + cos² phi), solved for sin² phi
                let t2 = det::powi(m * det::tan(delta), 2);
                det::asin((t2 * 2.0 / (1.0 + t2)).sqrt())
            };
            let outside = bound(1.001);
            assert!((margin(outside, delta) - 1.001).abs() < 1e-9);
            assert!(thetas().all(|theta| {
                let (te, tn) = tolerance_tangent(outside, delta, theta);
                turns_back(te, tn)
            }));
            let inside = bound(0.99);
            assert!(thetas().any(|theta| {
                let (te, tn) = tolerance_tangent(inside, delta, theta);
                !turns_back(te, tn)
            }));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
