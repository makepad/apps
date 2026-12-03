
    use super::*;
    use crate::eval::Frame;
    use core::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn near(a: Vec3, b: Vec3, tol: f64) -> bool {
        a.distance(b) <= tol
    }

    fn line(k: &Kernel, a: [f64; 3], b: [f64; 3]) -> Piece {
        let record = CurveRecord::Line { start: a, end: b };
        Piece::of_record(k, &record, [0.0, 1.0]).unwrap().unwrap()
    }

    /// Two lines end to end, 10 and 5 long, at a right angle: a point a fraction of the way is
    /// that fraction of the length along them, the joint is at 10/15, and it turns by π/2.
    #[test]
    fn a_chain_of_two_lines_runs_by_length() {
        let k = Kernel::default();
        let pieces = vec![
            line(&k, [0.0; 3], [10.0, 0.0, 0.0]),
            line(&k, [10.0, 0.0, 0.0], [10.0, 5.0, 0.0]),
        ];
        let mut chain = CurveChain::new(&k, pieces, Measure::Exact, true)
            .unwrap()
            .unwrap();
        assert!(near(chain.point(0.5).unwrap(), v(7.5, 0.0, 0.0), 1e-12));
        assert!(near(chain.point(0.8).unwrap(), v(10.0, 2.0, 0.0), 1e-12));
        assert!(near(chain.point(1.0).unwrap(), v(10.0, 5.0, 0.0), 1e-12));
        let joints = chain.joints();
        assert!(joints.len() == 1 && (joints[0] - 10.0 / 15.0).abs() < 1e-12);
        let (at, angle) = chain.sharpest_joint().unwrap();
        assert!(near(at, v(10.0, 0.0, 0.0), 1e-12));
        assert!((angle - FRAC_PI_2).abs() < 1e-12, "{angle}");
    }

    /// A half circle of radius 1 as a rational quadratic of two spans (a double knot at its
    /// quarter): a joint there, halfway along, and each span run by its own fraction, so the
    /// quarter and three quarters of the way are at 45° and 135° (each span is symmetric).
    #[test]
    fn a_half_circle_has_a_joint_at_its_quarter() {
        let k = Kernel::default();
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let record = CurveRecord::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [1.0, 0.0, 0.0, 1.0],
                [w, w, 0.0, w],
                [0.0, 1.0, 0.0, 1.0],
                [-w, w, 0.0, w],
                [-1.0, 0.0, 0.0, 1.0],
            ],
        };
        let half = Piece::of_record(&k, &record, [0.0, 1.0]).unwrap().unwrap();
        let mut chain = CurveChain::new(&k, vec![half], Measure::Exact, true)
            .unwrap()
            .unwrap();
        let joints = chain.joints();
        assert!(
            joints.len() == 1 && (joints[0] - 0.5).abs() < 1e-9,
            "{joints:?}"
        );
        assert!(near(chain.point(0.25).unwrap(), v(w, w, 0.0), 1e-12));
        assert!(near(chain.point(0.75).unwrap(), v(-w, w, 0.0), 1e-12));
    }

    /// A degree-one spline with a full knot at 0.5, from (0, 0, 0) to (1, 0, 0) to (1, 1, 0).
    /// Over [0.5, 0] the chain enters it at the knot, at (1, 0, 0), and runs toward the origin:
    /// its tangent there is the lower span's, −x, not the upper span's, −y. Over [0, 0.5] it
    /// leaves at the knot along +x, and over [0.5, 1] it enters there along +y.
    #[test]
    fn a_piece_takes_its_tangent_on_its_own_side_of_a_knot() {
        let k = Kernel::default();
        let record = CurveRecord::Spline {
            knots: vec![0.0, 0.0, 0.5, 1.0, 1.0],
            points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        };
        let piece = |interval: [f64; 2]| Piece::of_record(&k, &record, interval).unwrap().unwrap();
        let unit_of = |d: Option<Vec3>| d.map(|d| d / d.length()).unwrap();
        let back = piece([0.5, 0.0]);
        // the knot is inside the kernel's curve: above it the curve runs along +y, below it
        // along +x
        let knot = back.interval[0];
        assert!(near(
            unit_of(back.derivative(&k, knot, true)),
            v(0.0, 1.0, 0.0),
            1e-9
        ));
        assert!(near(
            unit_of(back.derivative(&k, knot, false)),
            v(1.0, 0.0, 0.0),
            1e-9
        ));
        for f in [0.0, 1.0] {
            assert!(
                near(unit_of(tangent(&k, &back, f)), v(-1.0, 0.0, 0.0), 1e-9),
                "{f}"
            );
        }
        assert!(near(
            unit_of(tangent(&k, &piece([0.0, 0.5]), 1.0)),
            v(1.0, 0.0, 0.0),
            1e-9
        ));
        assert!(near(
            unit_of(tangent(&k, &piece([0.5, 1.0]), 0.0)),
            v(0.0, 1.0, 0.0),
            1e-9
        ));
        assert!(near(
            unit_of(tangent(&k, &piece([1.0, 0.5]), 1.0)),
            v(0.0, -1.0, 0.0),
            1e-9
        ));
    }

    /// Sketch pieces that miss each other by more than the sketch gap are refused; a chain of
    /// sketch pieces is at most [`MAX_CHAIN_CURVES`] long, a chain of edges has no such limit.
    #[test]
    fn sketch_chains_meet_end_to_end_and_are_capped() {
        let k = Kernel::default();
        let apart = vec![
            line(&k, [0.0; 3], [10.0, 0.0, 0.0]),
            line(&k, [10.0, 1e-3, 0.0], [10.0, 5.0, 0.0]),
        ];
        let r = CurveChain::new(&k, apart, Measure::Exact, true).unwrap();
        assert_eq!(r.err(), Some(SourceRefusal::Apart));
        let many = |k: &Kernel| -> Vec<Piece> {
            (0..=MAX_CHAIN_CURVES)
                .map(|i| line(k, [i as f64, 0.0, 0.0], [i as f64 + 1.0, 0.0, 0.0]))
                .collect()
        };
        let r = CurveChain::new(&k, many(&k), Measure::Exact, true).unwrap();
        assert_eq!(r.err(), Some(SourceRefusal::Count));
        let mut edges = CurveChain::new(&k, many(&k), Measure::Sampled, false)
            .unwrap()
            .unwrap();
        let end = (MAX_CHAIN_CURVES + 1) as f64;
        assert!(near(edges.point(1.0).unwrap(), v(end, 0.0, 0.0), 1e-9));
        assert_eq!(edges.joints().len(), MAX_CHAIN_CURVES);
    }

    /// A piece over an interval that is not finite is not evaluated (the min and max of a NaN
    /// would drop it); a traced intersection curve is evaluated by its definition: here the
    /// line where the planes z = 0 and x = y meet, traced from a leader 0.001 off it, whose
    /// normal plane at t meets that line at (10t + 0.0005, 10t + 0.0005, 0).
    #[test]
    fn pieces_refuse_a_nan_interval_and_trace_an_intersection() {
        let k = Kernel::default();
        let record = CurveRecord::Line {
            start: [0.0; 3],
            end: [1.0, 0.0, 0.0],
        };
        for interval in [[f64::NAN, 1.0], [0.0, f64::NAN], [0.0, f64::INFINITY]] {
            let r = Piece::of_record(&k, &record, interval).unwrap();
            assert_eq!(r.err(), Some(SourceRefusal::NotEvaluated));
        }
        let h = core::f64::consts::FRAC_1_SQRT_2;
        let traced = CurveRecord::SurfaceIntersection {
            surfaces: [
                Box::new(SurfaceRecord::Plane {
                    origin: [0.0; 3],
                    u_axis: [1.0, 0.0, 0.0],
                    v_axis: [0.0, 1.0, 0.0],
                }),
                Box::new(SurfaceRecord::Plane {
                    origin: [0.0; 3],
                    u_axis: [h, h, 0.0],
                    v_axis: [0.0, 0.0, 1.0],
                }),
            ],
            leader: Box::new(CurveRecord::Spline {
                knots: vec![0.0, 0.0, 1.0, 1.0],
                points: vec![[0.0, 0.001, 0.0], [10.0, 10.001, 0.0]],
            }),
            tolerance: 1e-6,
        };
        let p = Piece::of_record(&k, &traced, [0.0, 1.0]).unwrap().unwrap();
        assert!(matches!(p.curve, PieceCurve::Traced(_)));
        for f in [0.0, 0.25, 1.0] {
            let want = 10.0 * f + 0.0005;
            assert!(near(along(&k, &p, f).unwrap(), v(want, want, 0.0), 1e-9));
        }
        let d = tangent(&k, &p, 0.5).unwrap();
        assert!(near(d / d.length(), v(h, h, 0.0), 1e-9), "{d:?}");
    }

    /// Collinear points are followed by the straight line through them, by chord length; a
    /// point that is not finite is refused.
    #[test]
    fn a_polyline_of_collinear_points_is_their_line() {
        let pts = [
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(3.0, 0.0, 0.0),
            v(6.0, 0.0, 0.0),
        ];
        let mut p = Polyline::new(&pts).unwrap().unwrap();
        for t in [0.0, 0.1, 0.5, 0.9, 1.0] {
            assert!(near(p.point(t).unwrap(), v(6.0 * t, 0.0, 0.0), 1e-12));
        }
        let bad = [v(0.0, 0.0, 0.0), v(f64::NAN, 0.0, 0.0)];
        assert_eq!(
            Polyline::new(&bad).unwrap().err(),
            Some(SourceRefusal::NotFinite)
        );
    }

    fn faces<'k>(
        k: &'k Kernel,
        edge: Piece,
        s: &SurfaceRecord,
        d: [[f64; 2]; 2],
        along: bool,
    ) -> EdgeFaces<'k> {
        let side = EdgeSide::of_record(k, edge, s, d, along).unwrap().unwrap();
        EdgeFaces::new(k, vec![side]).unwrap().unwrap()
    }

    /// The flat face y ∈ [−10, 0] of z = 0 along its edge on the x axis, its loop running the
    /// edge from x = 10 to 0: normal +z, outward +y (away from the face), and no curvature.
    #[test]
    fn the_frame_of_a_plane() {
        let k = Kernel::default();
        let plane = SurfaceRecord::Plane {
            origin: [0.0; 3],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        let edge = line(&k, [0.0; 3], [10.0, 0.0, 0.0]);
        let mut f = faces(&k, edge, &plane, [[0.0, 10.0], [-10.0, 0.0]], false);
        let frame = f.frame(v(5.0, 0.0, 0.0), v(1.0, 0.0, 0.0)).unwrap();
        assert!(near(frame.normal, v(0.0, 0.0, 1.0), 1e-12));
        assert!(near(frame.outward, v(0.0, 1.0, 0.0), 1e-12));
        assert!(
            frame.form.iter().all(|x| x.abs() < 1e-12),
            "{:?}",
            frame.form
        );
    }

    /// A cylinder of radius 10 about the x axis, the face below its edge along (x, 10, 0) (u from
    /// −π/2 to 0): normal +y, outward +z, straight along the edge (II(t, t) = 0) and bending
    /// toward the axis across it (II(b, b) = −1/10).
    #[test]
    fn the_frame_of_a_cylinder() {
        let k = Kernel::default();
        let cylinder = SurfaceRecord::Cylinder {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [0.0, 1.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 10.0,
        };
        let edge = line(&k, [0.0, 10.0, 0.0], [10.0, 10.0, 0.0]);
        let mut f = faces(&k, edge, &cylinder, [[-FRAC_PI_2, 0.0], [0.0, 10.0]], true);
        for x in [1.0, 5.0, 9.0] {
            let frame = f.frame(v(x, 10.0, 0.0), v(1.0, 0.0, 0.0)).unwrap();
            assert!(near(frame.normal, v(0.0, 1.0, 0.0), 1e-9), "{frame:?}");
            assert!(near(frame.outward, v(0.0, 0.0, 1.0), 1e-9), "{frame:?}");
            let [tt, tb, bb] = frame.form;
            assert!(tt.abs() < 1e-9 && tb.abs() < 1e-9, "{:?}", frame.form);
            assert!((bb + 0.1).abs() < 1e-9, "{:?}", frame.form);
        }
    }

    /// A sphere's face (its NURBS form, as a body holds it) along a meridian that ends at the
    /// pole: the frame is the sphere's partway, and refused at the pole, where the surface's
    /// first derivative along the longitude vanishes and it has no normal from them.
    #[test]
    fn the_frame_of_a_sphere_is_refused_at_its_pole() {
        let k = Kernel::default();
        let sphere = SurfaceRecord::Sphere {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 10.0,
        };
        let (form, domain) =
            crate::eval::form::surface(&sphere, [[0.0, FRAC_PI_2], [0.0, FRAC_PI_2]]).unwrap();
        let meridian = CurveRecord::Circle {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 10.0,
        };
        let edge = Piece::of_record(&k, &meridian, [0.0, FRAC_PI_2])
            .unwrap()
            .unwrap();
        let mut f = faces(&k, edge, &form, domain, false);
        let (s, c) = (
            crate::math::det::sin(FRAC_PI_4),
            crate::math::det::cos(FRAC_PI_4),
        );
        let mid = v(10.0 * c, 0.0, 10.0 * s);
        let frame = f.frame(mid, v(-s, 0.0, c)).unwrap();
        assert!(
            (frame.normal.dot(mid / 10.0).abs() - 1.0).abs() < 1e-9,
            "{frame:?}"
        );
        assert!(f.frame(v(0.0, 0.0, 10.0), v(-1.0, 0.0, 0.0)).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
