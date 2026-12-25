
    use super::*;
    use solidcore::eval::SurfaceEval;

    fn line(start: [f64; 3], end: [f64; 3]) -> Curve {
        Curve::Line { start, end }
    }

    const P: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [0.0, 10.0, 0.0],
        [10.0, 10.0, 5.0],
    ];

    #[test]
    fn a_network_of_four_lines_is_the_bilinear_patch() {
        let (sheet, bound) = gordon(
            &[line(P[0], P[1]), line(P[2], P[3])],
            &[line(P[0], P[2]), line(P[1], P[3])],
        )
        .unwrap();
        assert!(bound <= 1e-9, "{bound}");
        assert_eq!(sheet.faces.len(), 1);
        let face = &sheet.faces[0];
        let eval =
            SurfaceEval::new(&solidcore_convert::surface(face.parameters()).unwrap()).unwrap();
        let [[u0, u1], [v0, v1]] = face.domain;
        for (a, b) in [(0.0, 0.0), (0.3, 0.7), (1.0, 0.5), (0.5, 1.0)] {
            let p = eval
                .point([u0 + a * (u1 - u0), v0 + b * (v1 - v0)])
                .unwrap();
            let want = |i: usize| {
                (1.0 - b) * ((1.0 - a) * P[0][i] + a * P[1][i])
                    + b * ((1.0 - a) * P[2][i] + a * P[3][i])
            };
            assert!(
                (p.x - want(0)).abs() < 1e-9
                    && (p.y - want(1)).abs() < 1e-9
                    && (p.z - want(2)).abs() < 1e-9,
                "{p:?} at ({a}, {b})"
            );
        }
    }

    #[test]
    fn mismatched_networks_are_refused_naming_the_pair() {
        let flat = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
        ];
        let us = [line(flat[0], flat[1]), line(flat[2], flat[3])];
        // the second v-curve stops short of the second u-curve
        assert_eq!(
            gordon(
                &us,
                &[line(flat[0], flat[2]), line(flat[1], [10.0, 5.0, 0.0])]
            ),
            Err(Error::NoCrossing {
                u: 1,
                v: 1,
                count: 0
            })
        );
        // a family out of order
        assert_eq!(
            gordon(
                &[line(flat[2], flat[3]), line(flat[0], flat[1])],
                &[line(flat[0], flat[2]), line(flat[1], flat[3])]
            ),
            Err(Error::Argument)
        );
        // one curve a family
        assert_eq!(gordon(&us[..1], &us), Err(Error::Argument));
    }

    #[test]
    fn a_network_of_cubic_splines_builds() {
        // two clamped cubic u-curves (x linear in their parameter, z bent), crossed at t = 0,
        // 1/2 and 1 by straight v-curves: crossings at common parameters on both families
        let zs = [[0.0, 2.0, -1.0, 0.0], [1.0, -2.0, 3.0, 1.0]];
        let ys = [0.0, 10.0];
        let cubic = |y: f64, z: [f64; 4]| Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            points: (0..4)
                .map(|i| [10.0 * f64::from(i) / 3.0, y, z[i as usize]])
                .collect(),
        };
        // the cubic's point at t (Bernstein form)
        let at = |y: f64, z: [f64; 4], t: f64| {
            let s = 1.0 - t;
            let b = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            [10.0 * t, y, (0..4).map(|i| b[i] * z[i]).sum::<f64>()]
        };
        let us: Vec<Curve> = (0..2).map(|k| cubic(ys[k], zs[k])).collect();
        let vs: Vec<Curve> = [0.0, 0.5, 1.0]
            .map(|t| line(at(ys[0], zs[0], t), at(ys[1], zs[1], t)))
            .to_vec();
        let (sheet, bound) = gordon(&us, &vs).unwrap();
        assert_eq!(sheet.faces.len(), 1);
        assert!(bound <= 1e-6, "{bound}");
    }

    /// The points of a record surface on an `n` × `n` grid of its domain.
    fn grid(s: &Surface, n: usize) -> Vec<Vec3> {
        let Surface::Spline {
            u_knots, v_knots, ..
        } = s
        else {
            panic!("not a spline: {s:?}");
        };
        let eval = SurfaceEval::new(&solidcore_convert::surface(s).unwrap()).unwrap();
        let (u0, u1) = (u_knots[0], *u_knots.last().unwrap());
        let (v0, v1) = (v_knots[0], *v_knots.last().unwrap());
        let mut out = Vec::new();
        for i in 0..=n {
            for j in 0..=n {
                let (a, b) = (i as f64 / n as f64, j as f64 / n as f64);
                out.push(
                    eval.point([u0 + a * (u1 - u0), v0 + b * (v1 - v0)])
                        .unwrap(),
                );
            }
        }
        out
    }

    fn points(a: [f64; 3], b: [f64; 3]) -> BoundaryCurve {
        BoundaryCurve::Points(vec![a, b])
    }

    fn edges(pieces: Vec<EdgePiece>, continuity: Continuity) -> BoundaryCurve {
        BoundaryCurve::Edges {
            pieces,
            continuity,
            strength: 1.0,
        }
    }

    fn edge(curve: Curve, interval: [f64; 2], beside: Option<Beside>) -> EdgePiece {
        EdgePiece {
            curve,
            interval,
            beside,
        }
    }

    const U0: CurveId = CurveId {
        family: Family::U,
        index: 0,
    };

    /// A loft between two parallel lines is the plane strip between them, z = y / 2.
    #[test]
    fn a_boundary_surface_lofts_two_lines() {
        let s = boundary_surface(
            &[
                points([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                points([0.0, 10.0, 5.0], [10.0, 10.0, 5.0]),
            ],
            &[],
            0.01,
            1e-4,
        )
        .unwrap();
        for p in grid(&s, 8) {
            assert!((p.z - p.y / 2.0).abs() < 1e-9, "{p:?}");
            assert!((-1e-9..=10.0 + 1e-9).contains(&p.x), "{p:?}");
        }
    }

    /// The kernel's sides pass through: a loft of two lines is open, its sides the two lines and
    /// no curve across; a loft of rings of points round the z-axis at z = 0, 10 and 20 (each 64
    /// points of the circle of radius 10, its last point its first again) closes round, the
    /// tube's ends the first and last ring.
    #[test]
    fn the_sides_the_kernel_placed_pass_through() {
        let (_, open) = boundary_surface_with_sides(
            &[
                points([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                points([0.0, 10.0, 5.0], [10.0, 10.0, 5.0]),
            ],
            &[],
            0.01,
            1e-4,
        )
        .unwrap();
        let u = |index: usize| CurveId {
            family: Family::U,
            index,
        };
        assert_eq!(
            open,
            NetworkSides {
                closed: false,
                u_ends: [u(0), u(1)],
                v_ends: None
            }
        );
        let ring = |z: f64| {
            BoundaryCurve::Points(
                (0..=64)
                    .map(|k| {
                        let a = std::f64::consts::TAU * f64::from(k) / 64.0;
                        [10.0 * a.cos(), 10.0 * a.sin(), z]
                    })
                    .collect(),
            )
        };
        let (_, tube) =
            boundary_surface_with_sides(&[ring(0.0), ring(10.0), ring(20.0)], &[], 0.01, 1e-4)
                .unwrap();
        assert_eq!(
            tube,
            NetworkSides {
                closed: true,
                u_ends: [u(0), u(2)],
                v_ends: None
            }
        );
    }

    /// A network whose last cross curve passes 2 mm above the last curve is refused as the
    /// kernel names it; a G1 chain of edges with no face beside it is an argument error.
    #[test]
    fn boundary_surfaces_are_refused() {
        let miss = boundary_surface(
            &[
                points([0.0; 3], [10.0, 0.0, 0.0]),
                points([0.0, 10.0, 0.0], [10.0, 10.0, 0.0]),
            ],
            &[
                points([0.0; 3], [0.0, 10.0, 0.0]),
                points([10.0, 0.0, 2.0], [10.0, 10.0, 2.0]),
            ],
            0.01,
            1e-4,
        );
        assert!(
            matches!(
                miss,
                Err(Error::Boundary(NetworkSurfaceRefusal::Miss { .. }))
            ),
            "{miss:?}"
        );
        let bare = edges(
            vec![edge(line([0.0; 3], [10.0, 0.0, 0.0]), [0.0, 1.0], None)],
            Continuity::G1,
        );
        let far = points([0.0, 10.0, 5.0], [10.0, 10.0, 5.0]);
        assert_eq!(
            boundary_surface(&[bare, far], &[], 0.01, 1e-4),
            Err(Error::Argument)
        );
    }

    /// A G1 edge's tangent strength reaches the kernel (#24168): the edge along x on the plane
    /// z = 0 (the face on y < 0, its loop running the edge against the chain), the far line at
    /// (y, z) = (10, 5). Across two curves the section is the quadratic with the edge's value
    /// and tangent and the far line's value; the tangent is `σ` times the step's length along
    /// +y, `σ √125`, so at mid-section `y = σ √125 / 4 + 10 / 4` (and `z = 5 / 4`). Lines and a
    /// constant tangent lie in the fitting space: exact to rounding. A strength out of range is
    /// the kernel's refusal, passed on.
    #[test]
    fn a_tangent_strength_reaches_the_kernel() {
        let plane = Beside {
            surface: Surface::Plane {
                origin: [0.0; 3],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, 1.0, 0.0],
            },
            domain: [[0.0, 10.0], [-10.0, 0.0]],
            along: false,
        };
        let edge = |strength: f64| BoundaryCurve::Edges {
            pieces: vec![edge(
                line([0.0; 3], [10.0, 0.0, 0.0]),
                [0.0, 1.0],
                Some(plane.clone()),
            )],
            continuity: Continuity::G1,
            strength,
        };
        let far = || points([0.0, 10.0, 5.0], [10.0, 10.0, 5.0]);
        for sigma in [0.5, 1.0, 2.0] {
            let s = boundary_surface(&[edge(sigma), far()], &[], 0.01, 1e-4).unwrap();
            let mid = grid(&s, 2)[4];
            let want = sigma * 125.0_f64.sqrt() / 4.0 + 2.5;
            assert!(
                (mid.y - want).abs() < 1e-9 && (mid.z - 1.25).abs() < 1e-9,
                "σ = {sigma}: {mid:?}, want y = {want}"
            );
        }
        let r = boundary_surface(&[edge(5.0), far()], &[], 0.01, 1e-4);
        assert_eq!(
            r,
            Err(Error::Boundary(NetworkSurfaceRefusal::StrengthOutOfRange {
                curve: U0,
                strength: 5.0
            }))
        );
    }

    /// An edge whose curve is a traced intersection (the line where z = 0 and x = y meet,
    /// traced from a leader 0.001 off it) builds as a curve inside a loft: the surface is the
    /// plane x = y through it and the lines either side.
    #[test]
    fn an_edge_on_a_traced_intersection_builds() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let traced = Curve::SurfaceIntersection {
            surfaces: [
                Box::new(Surface::Plane {
                    origin: [0.0; 3],
                    u_axis: [1.0, 0.0, 0.0],
                    v_axis: [0.0, 1.0, 0.0],
                }),
                Box::new(Surface::Plane {
                    origin: [0.0; 3],
                    u_axis: [h, h, 0.0],
                    v_axis: [0.0, 0.0, 1.0],
                }),
            ],
            leader: Box::new(Curve::Spline {
                knots: vec![0.0, 0.0, 1.0, 1.0],
                points: vec![[0.0, 0.001, 0.0], [10.0, 10.001, 0.0]],
            }),
            tolerance: 1e-6,
        };
        let s = boundary_surface(
            &[
                points([0.0, 0.0, -5.0], [10.0, 10.0, -5.0]),
                edges(vec![edge(traced, [0.0, 1.0], None)], Continuity::G0),
                points([0.0, 0.0, 5.0], [10.0, 10.0, 5.0]),
            ],
            &[],
            0.01,
            1e-4,
        )
        .unwrap();
        for p in grid(&s, 8) {
            assert!((p.x - p.y).abs() < 1e-6, "{p:?}");
        }
    }

    /// An edge's interval that is not finite is refused as an edge that cannot be evaluated,
    /// a curve or a face beside an edge the kernel cannot make is refused naming the curve, and
    /// a chain of more edges than a sketch chain may have (1001) builds.
    #[test]
    fn edge_chains_name_what_the_kernel_refuses() {
        let far = || points([0.0, 10.0, 5.0], [10.0, 10.0, 5.0]);
        let source = |problem| Err(Error::BoundarySource { curve: U0, problem });
        for interval in [[f64::NAN, 1.0], [0.0, f64::NAN]] {
            let nan = edges(
                vec![edge(line([0.0; 3], [10.0, 0.0, 0.0]), interval, None)],
                Continuity::G0,
            );
            assert_eq!(
                boundary_surface(&[nan, far()], &[], 0.01, 1e-4),
                source(SourceRefusal::NotEvaluated)
            );
        }
        // a spline with two knots too few for its points
        let bad = Curve::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0; 3], [5.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
        };
        let r = boundary_surface(
            &[
                edges(vec![edge(bad, [0.0, 1.0], None)], Continuity::G0),
                far(),
            ],
            &[],
            0.01,
            1e-4,
        );
        assert!(
            matches!(
                r,
                Err(Error::BoundarySource {
                    curve: U0,
                    problem: SourceRefusal::Refused(_)
                })
            ),
            "{r:?}"
        );
        // a plane whose axes are not square: read as its bilinear spline (the same plane), the
        // edge's face no longer refused, so the surface builds
        let skew = Beside {
            surface: Surface::Plane {
                origin: [0.0; 3],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [1.0, 1.0, 0.0],
            },
            domain: [[0.0, 10.0], [-10.0, 0.0]],
            along: false,
        };
        let r = boundary_surface(
            &[
                edges(
                    vec![edge(
                        line([0.0; 3], [10.0, 0.0, 0.0]),
                        [0.0, 1.0],
                        Some(skew),
                    )],
                    Continuity::G1,
                ),
                far(),
            ],
            &[],
            0.01,
            1e-4,
        );
        assert!(r.is_ok(), "{r:?}");
        let n = sources::MAX_CHAIN_CURVES + 1;
        let step = 10.0 / n as f64;
        let many = (0..n)
            .map(|i| {
                let x = i as f64 * step;
                edge(line([x, 0.0, 0.0], [x + step, 0.0, 0.0]), [0.0, 1.0], None)
            })
            .collect();
        let s = boundary_surface(&[edges(many, Continuity::G0), far()], &[], 0.01, 1e-4).unwrap();
        for p in grid(&s, 8) {
            assert!((p.z - p.y / 2.0).abs() < 1e-6, "{p:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
