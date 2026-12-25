
    use super::super::Motion;
    use super::*;

    fn frame() -> ScrewFrame {
        ScrewFrame::of(&Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 1.0,
            rise: 1.0,
        })
        .unwrap()
    }

    /// A cubic spline along x from 5 to 15 (in the frame's own directions), at height nought, its
    /// `y` nought but for one control point, raised by `height` over knots 0.01 wide about the
    /// middle: a bump 0.04 of the edge wide.
    fn bumped(f: &ScrewFrame, height: f64) -> Curve {
        let mut knots = vec![0.0; 4];
        knots.extend((-2..=2).map(|i| 0.47 + 0.01 * f64::from(i)));
        knots.extend([1.0; 4]);
        let points = (0..9)
            .map(|i| {
                let x = 5.0 + 10.0 * (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                let y = if i == 4 { height } else { 0.0 };
                [0, 1, 2].map(|k| x * f.x[k] + y * f.y[k])
            })
            .collect();
        Curve::Spline { knots, points }
    }

    /// A straight edge passing 9.999 from a screw's axis: within a reach of 10 only the 0.283
    /// about its nearest point, at `f* ± √(10² − 9.999²)/60`, whichever way it runs, whole or in
    /// two Bézier pieces; and one passing 10.001 off is never within it.
    #[test]
    fn an_edge_grazing_the_reach_is_found() {
        let f = frame();
        let star = 32.5 / 64.0;
        let place = |s: f64, off: f64| {
            let x = 60.0 * (s - star);
            [0, 1, 2].map(|k| x * f.x[k] + off * f.y[k])
        };
        let half = det::sqrt(100.0 - 9.999 * 9.999) / 60.0;
        let edge = |off: f64| {
            [
                Curve::Line {
                    start: place(0.0, off),
                    end: place(1.0, off),
                },
                Curve::Spline {
                    knots: vec![0.0, 0.0, star, 1.0, 1.0],
                    points: [0.0, star, 1.0].map(|s| place(s, off)).to_vec(),
                },
            ]
        };
        for c in edge(9.999) {
            let path = EdgePath::new(&f, &c, [0.0, 1.0]).unwrap();
            let parts = path.within_reach(false, 10.0).unwrap();
            assert_eq!(parts.len(), 1, "{parts:?}");
            let [a, b] = parts[0];
            assert!((a - (star - half)).abs() <= 1e-12, "{a}");
            assert!((b - (star + half)).abs() <= 1e-12, "{b}");
            let [a, b] = path.within_reach(true, 10.0).unwrap()[0];
            assert!((a - (1.0 - star - half)).abs() <= 1e-12, "{a}");
            assert!((b - (1.0 - star + half)).abs() <= 1e-12, "{b}");
        }
        for c in edge(10.001) {
            let path = EdgePath::new(&f, &c, [0.0, 1.0]).unwrap();
            assert!(path.within_reach(false, 10.0).unwrap().is_empty());
        }
    }

    /// A wave along an edge, `ρ = 10 - 0.001 T(s)` with `T` the Chebyshev
    /// polynomial of degree 7: it crosses the reach 7 times, at `T`'s noughts, wherever samples
    /// would fall.
    #[test]
    fn every_crossing_of_the_reach_is_found() {
        let f = frame();
        // T7 on [0, 1] (its argument 2 s - 1) in Bernstein form: (-1)^(7-i) C(14, 2 i) / C(7, i)
        let c14 = [1.0, 91.0, 1001.0, 3003.0, 3003.0, 1001.0, 91.0, 1.0];
        let c7 = [1.0, 7.0, 21.0, 35.0, 35.0, 21.0, 7.0, 1.0];
        let points = (0..8)
            .map(|i| {
                let sign = if i % 2 == 0 { -1.0 } else { 1.0 };
                let r = 10.0 - 0.001 * sign * c14[i] / c7[i];
                let z = f64::from(u32::try_from(i).unwrap()) / 7.0;
                [0, 1, 2].map(|k| r * f.x[k] + z * f.axis[k])
            })
            .collect();
        let mut knots = vec![0.0; 8];
        knots.extend([1.0; 8]);
        let path = EdgePath::new(&f, &Curve::Spline { knots, points }, [0.0, 1.0]).unwrap();
        let parts = path.within_reach(false, 10.0).unwrap();
        let mut ends: Vec<f64> = parts.iter().flatten().copied().collect();
        // T7 is -1 at the start (outside) and 1 at the end (inside)
        assert_eq!(ends.pop(), Some(1.0));
        assert_eq!(ends.len(), 7, "{parts:?}");
        for (k, e) in ends.iter().rev().enumerate() {
            let k = f64::from(u32::try_from(k).unwrap());
            let root = det::cos((2.0 * k + 1.0) * core::f64::consts::PI / 14.0);
            assert!((e - 0.5 * (1.0 + root)).abs() < 1e-9, "{e}");
        }
    }

    /// The edge's shadow is proved along a segment when it is straight, and not when a bump that
    /// no sixteenth of the edge falls on turns part of it aside: its height `ζ = -lead · θ` strays
    /// by about `lead · height / 10`.
    #[test]
    fn a_bump_between_the_points_a_shadow_is_fitted_through_is_not_proved() {
        let f = frame();
        let held = |height: f64| {
            let path = EdgePath::new(&f, &bumped(&f, height), [0.0, 1.0]).unwrap();
            let line = Against::Segment([5.0, 0.0], [15.0, 0.0]);
            path.held([0.0, 1.0], false, line, 0.0, 1e-6)
        };
        let straight = held(0.0).unwrap();
        assert!(straight.theta[1] - straight.theta[0] < 1e-6 && straight.zeta[1] < 1e-6);
        assert!(held(1e-6).is_some());
        assert!(held(1e-3).is_none());
        // on every sixteenth of the edge the bumped edge is the straight one
        let c = crate::eval::CurveEval::new(&bumped(&f, 1e-3)).unwrap();
        for i in 0..=16 {
            let p = c.point(f64::from(i) / 16.0).unwrap();
            assert!(dot([p.x, p.y, p.z], f.y).abs() < 1e-15, "{i}");
        }
    }

    /// A straight edge passing the axis at 5, 10 long either way: its shadow against its own
    /// quintic through 65 even points is proved within 1e-6, its angles are its ends' and its
    /// heights hold `ζ = z - lead θ` of a thousand points on it.
    #[test]
    fn a_shadow_is_proved_along_its_own_fit() {
        let f = frame();
        let place = |s: f64| {
            let x = 20.0 * s - 10.0;
            [0, 1, 2].map(|k| 5.0 * f.x[k] + x * f.y[k] + 3.0 * s * f.axis[k])
        };
        let edge = Curve::Line {
            start: place(0.0),
            end: place(1.0),
        };
        let path = EdgePath::new(&f, &edge, [0.0, 1.0]).unwrap();
        let shadow = |s: f64| {
            let (r, t, z) = f.coordinates(place(s), 0.0).unwrap();
            ([r, 0.0, z], t)
        };
        let fit = |n: u32| {
            let data: Vec<crate::math::Vec3> = (0..=n)
                .map(|i| {
                    let [x, y, z] = shadow(f64::from(i) / f64::from(n)).0;
                    crate::math::Vec3::new(x, y, z)
                })
                .collect();
            let method = crate::nurbs::crv_fit::p1::ParamMethod::Uniform;
            let c = crate::nurbs::crv_fit::p2::interp(&data, 5, method).unwrap();
            let points: Vec<V> = c.cpts().iter().map(|h| [h.x, h.y, h.z]).collect();
            (c.knots().to_vec(), points)
        };
        let (knots, points) = fit(64);
        let against = Against::Fit(&knots, &points);
        let held = path.held([0.0, 1.0], false, against, 0.0, 1e-6).unwrap();
        for i in 0..=1000 {
            let ([_, _, z], t) = shadow(f64::from(i) / 1000.0);
            assert!(held.theta[0] <= t && t <= held.theta[1]);
            assert!(held.zeta[0] <= z && z <= held.zeta[1]);
        }
        let end = det::atan(2.0);
        assert!((held.theta[1] - end).abs() < 1e-3 && (held.theta[0] + end).abs() < 1e-3);
        // too few points: not within it
        let (knots, points) = fit(8);
        let against = Against::Fit(&knots, &points);
        assert!(path.held([0.0, 1.0], false, against, 0.0, 1e-6).is_none());
    }

    /// The angles a square patch of a plane-like spline face spans are its corners', whatever its
    /// middle; one that reaches round the axis has none.
    #[test]
    fn a_face_spans_its_control_points_angles() {
        let f = frame();
        let at =
            |x: f64, y: f64, z: f64| [0, 1, 2].map(|k| x * f.x[k] + y * f.y[k] + z * f.axis[k]);
        let flat = |x: f64| Surface::Spline {
            u_knots: vec![0.0, 0.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![
                vec![at(x, -2.0, 0.0), at(x, -2.0, 1.0)],
                vec![at(x, 2.0, 0.0), at(x, 2.0, 1.0)],
            ],
        };
        let whole = [[0.0, 1.0]; 2];
        let [lo, hi] = angles_held(&f, &[(flat(4.0), whole)], &[], &[], [0.1; 2], 9.0).unwrap();
        let want = det::atan(0.5);
        assert!(
            (lo + want).abs() < 1e-12 && (hi - want).abs() < 1e-12,
            "{lo} {hi}"
        );
        assert!(angles_held(&f, &[(flat(-1.0), whole)], &[], &[], [0.1; 2], 9.0).is_none());
        // the same past the reach is not looked at
        let far = angles_held(
            &f,
            &[(flat(4.0), whole), (flat(-20.0), whole)],
            &[],
            &[],
            [0.1; 2],
            9.0,
        );
        assert!(far.is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
