
    use super::*;
    use crate::eval::geometry::Frame;
    use crate::math::det;

    /// The bench's grinding wheel (swept/torus-screwed-through-rod): a torus of radii 6 and 2
    /// about (11.5, 0, 0), its axis (0, cos h, −sin h), screwed about z at a lead of 30.
    fn wheel_and_screw() -> (Surface, Motion) {
        let h = det::atan(core::f64::consts::TAU * 5.5 / 30.0);
        let z = [0.0, det::cos(h), -det::sin(h)];
        let x = [1.0, 0.0, 0.0];
        let y = [
            z[1] * x[2] - z[2] * x[1],
            z[2] * x[0] - z[0] * x[2],
            z[0] * x[1] - z[1] * x[0],
        ];
        let torus = Surface::Torus {
            frame: Frame {
                origin: [11.5, 0.0, 0.0],
                x_axis: x,
                y_axis: y,
            },
            major_radius: 6.0,
            minor_radius: 2.0,
            tube_start: 0.0,
        };
        let screw = Motion::Screw {
            point: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            angle: 8.0,
            rise: 30.0 * 8.0 / core::f64::consts::TAU,
        }
        .checked()
        .unwrap();
        (torus, screw)
    }

    /// The largest distance from dense samples of each curve to the characteristic (Newton's
    /// projection onto it from the torus point nearest each sample): an upper bound on the
    /// curve's error, measured independently of the fit's own check.
    fn residual(surface: &Surface, motion: &Motion, curves: &[Curve]) -> f64 {
        let eval = SurfaceEval::new(surface).unwrap();
        let t = Traceable {
            eval,
            motion,
            domain: [[0.0, core::f64::consts::TAU]; 2],
        };
        let mut worst = 0.0f64;
        for c in curves {
            let Curve::Spline { knots, points } = c else {
                panic!("a traced curve is a spline");
            };
            let (a, b) = (knots[0], knots[knots.len() - 1]);
            for i in 0..=2000 {
                let s = a + (b - a) * f64::from(i) / 2000.0;
                let p = spline_at(knots, points, s).unwrap();
                // the torus point nearest p: its own angles
                let Surface::Torus { frame, .. } = surface else {
                    unreachable!()
                };
                let zf = [
                    frame.x_axis[1] * frame.y_axis[2] - frame.x_axis[2] * frame.y_axis[1],
                    frame.x_axis[2] * frame.y_axis[0] - frame.x_axis[0] * frame.y_axis[2],
                    frame.x_axis[0] * frame.y_axis[1] - frame.x_axis[1] * frame.y_axis[0],
                ];
                let r = sub(p, frame.origin);
                let (lx, ly, lz) = (dot(r, frame.x_axis), dot(r, frame.y_axis), dot(r, zf));
                let u = det::atan2(ly, lx).rem_euclid(core::f64::consts::TAU);
                let v = det::atan2(lz, det::hypot(lx, ly) - 6.0).rem_euclid(core::f64::consts::TAU);
                // the characteristic's point nearest it, independently of the fit's own probes
                let on = project(&t, [u, v], 0.1).expect("the characteristic near the curve");
                let q = t.point(on).unwrap();
                worst = worst.max(norm(sub(q, p)));
            }
        }
        worst
    }

    #[test]
    fn a_torus_screwed_off_its_axis_is_traced_within_the_tolerance() {
        let (torus, screw) = wheel_and_screw();
        let points = [[13.5, 0.0, 0.0], [3.5, 0.0, 0.0]];
        let reach = Reach {
            points: &points,
            bulge: 8.0,
        };
        let tol = tolerance(reach);
        {
            let eval = SurfaceEval::new(&torus).unwrap();
            let domain = domain_of(&torus, &eval, reach).unwrap();
            let t = Traceable {
                eval,
                motion: &screw,
                domain,
            };
            let chains = chains(&t).expect("chains");
            for c in chains {
                let n = c.len();
                let closed = c.first() == c.last();
                let uv = thinned(&t, c).expect("thinned");
                let m = uv.len();
                let pieces = fitted_pieces(&t, &uv, tol, SPLITS).map(|p| p.len());
                eprintln!("chain: {n} points ({m} thinned), closed {closed}, pieces {pieces:?}");
            }
        }
        let traced = traced(&torus, &screw, reach, tol, None).unwrap();
        assert!(!traced.curves.is_empty());
        assert!(
            traced.error <= tol,
            "measured {} against {tol}",
            traced.error
        );
        // n̂ · v̂ changes by about |∇g| ~ 1/r per unit along the surface: the residual bounds
        // the distance from the characteristic by r times it
        let res = residual(&torus, &screw, &traced.curves);
        eprintln!(
            "torus screwed: {} curves, measured error {:.3e} (tolerance {tol:.3e}), residual {res:.3e}",
            traced.curves.len(),
            traced.error
        );
        assert!(res <= 4.0 * tol, "residual {res}");
    }

    #[test]
    fn a_ring_slid_aslant_is_traced_within_the_tolerance() {
        let torus = Surface::Torus {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            major_radius: 6.0,
            minor_radius: 2.0,
            tube_start: 0.0,
        };
        let slide = Motion::Slide {
            by: [1.0, 0.0, 1.0],
        }
        .checked()
        .unwrap();
        let points = [[8.0, 0.0, 0.0], [-8.0, 0.0, 0.0]];
        let reach = Reach {
            points: &points,
            bulge: 8.0,
        };
        let tol = tolerance(reach);
        let traced = traced(&torus, &slide, reach, tol, None).unwrap();
        assert!(!traced.curves.is_empty());
        assert!(traced.error <= tol, "measured {}", traced.error);
        let res = residual(&torus, &slide, &traced.curves);
        eprintln!(
            "ring slid aslant: {} curves, measured error {:.3e} (tolerance {tol:.3e}), residual {res:.3e}",
            traced.curves.len(),
            traced.error
        );
        assert!(res <= 4.0 * tol, "residual {res}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
