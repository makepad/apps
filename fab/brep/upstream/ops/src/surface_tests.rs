
    use super::*;
    use solidcore::eval::SurfaceEval;
    use solidcore::math::det;
    use solidcore_record::brep::{Face, Frame};

    fn line(start: [f64; 3], end: [f64; 3]) -> Curve {
        Curve::Line { start, end }
    }

    /// The point of `face` at the fractions `s`, `t` of its domain.
    fn at(face: &Face, s: f64, t: f64) -> [f64; 3] {
        let surface = face.nurbs.as_ref().unwrap_or(&face.surface);
        let eval = SurfaceEval::new(&solidcore_convert::surface(surface).unwrap()).unwrap();
        let [[u0, u1], [v0, v1]] = face.domain;
        let p = eval
            .point([u0 + s * (u1 - u0), v0 + t * (v1 - v0)])
            .unwrap();
        [p.x, p.y, p.z]
    }

    fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
    }

    fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
        [
            a[0] + t * (b[0] - a[0]),
            a[1] + t * (b[1] - a[1]),
            a[2] + t * (b[2] - a[2]),
        ]
    }

    /// A twisted quadrilateral's corners.
    const P: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 5.0],
        [0.0, 10.0, 0.0],
    ];

    #[test]
    fn four_lines_bound_the_bilinear_patch() {
        // The second line runs backwards: it is turned to run on from the first.
        let curves = [
            line(P[0], P[1]),
            line(P[2], P[1]),
            line(P[2], P[3]),
            line(P[3], P[0]),
        ];
        let sheet = boundary(&curves).unwrap();
        assert_eq!(sheet.faces.len(), 1);
        let face = &sheet.faces[0];
        let corners = [
            at(face, 0.0, 0.0),
            at(face, 1.0, 0.0),
            at(face, 0.0, 1.0),
            at(face, 1.0, 1.0),
        ];
        // its corners are the quadrilateral's
        for p in P {
            assert!(
                corners.iter().any(|c| near(*c, p, 1e-9)),
                "{p:?} in {corners:?}"
            );
        }
        // the middle of each line is on it, at the middle of a side
        let sides = [
            at(face, 0.5, 0.0),
            at(face, 0.5, 1.0),
            at(face, 0.0, 0.5),
            at(face, 1.0, 0.5),
        ];
        for i in 0..4 {
            let m = lerp(P[i], P[(i + 1) % 4], 0.5);
            assert!(
                sides.iter().any(|c| near(*c, m, 1e-9)),
                "{m:?} in {sides:?}"
            );
        }
        // and every point is the bilinear blend of its corners
        for s in [0.1, 0.25, 0.5, 0.8] {
            for t in [0.2, 0.5, 0.7] {
                let blend = lerp(
                    lerp(corners[0], corners[1], s),
                    lerp(corners[2], corners[3], s),
                    t,
                );
                assert!(near(at(face, s, t), blend, 1e-9), "at ({s}, {t})");
            }
        }
    }

    /// The quadratic spline from `a` to `b` whose middle control point stands `up` above the
    /// chord's middle.
    fn bulge(a: [f64; 3], b: [f64; 3], up: f64) -> Curve {
        let m = lerp(a, b, 0.5);
        Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![a, [m[0], m[1], m[2] + up], b],
        }
    }

    /// The point of a quadratic Bézier spline at `s`.
    fn on(c: &Curve, s: f64) -> [f64; 3] {
        let Curve::Spline { points, .. } = c else {
            panic!("a spline")
        };
        lerp(
            lerp(points[0], points[1], s),
            lerp(points[1], points[2], s),
            s,
        )
    }

    /// The four sides of `face`, each at the fraction `s` of its range.
    fn sides_at(face: &Face, s: f64) -> [[f64; 3]; 4] {
        [
            at(face, s, 0.0),
            at(face, s, 1.0),
            at(face, 0.0, s),
            at(face, 1.0, s),
        ]
    }

    /// Whether the point of `c` at every sampled fraction is a side of `face` at that fraction
    /// or at its complement (a side may run either way).
    fn a_side_of(face: &Face, c: &Curve) -> bool {
        (0..=8).all(|i| {
            let s = f64::from(i) / 8.0;
            let p = on(c, s);
            sides_at(face, s)
                .iter()
                .chain(&sides_at(face, 1.0 - s))
                .any(|q| near(*q, p, 1e-9))
        })
    }

    #[test]
    fn four_splines_are_the_sides_of_their_patch() {
        let curves: Vec<Curve> = (0..4)
            .map(|i| bulge(P[i], P[(i + 1) % 4], 1.0 + i as f64))
            .collect();
        let sheet = boundary(&curves).unwrap();
        assert_eq!(sheet.faces.len(), 1);
        for c in &curves {
            assert!(a_side_of(&sheet.faces[0], c), "{c:?}");
        }
    }

    #[test]
    fn three_splines_bound_a_patch_with_a_side_at_a_corner() {
        let p = [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [20.0, 35.0, 0.0]];
        let curves: Vec<Curve> = (0..3).map(|i| bulge(p[i], p[(i + 1) % 3], 1.2)).collect();
        let sheet = boundary(&curves).unwrap();
        assert_eq!(sheet.faces.len(), 1);
        let face = &sheet.faces[0];
        for c in &curves {
            assert!(a_side_of(face, c), "{c:?}");
        }
        // the fourth side is the corner where the third curve meets the first
        let collapsed = [0.0, 0.25, 0.5, 1.0].map(|s| sides_at(face, s));
        assert!(
            (0..4).any(|k| collapsed.iter().all(|sides| near(sides[k], p[0], 1e-9))),
            "{collapsed:?}"
        );
    }

    #[test]
    fn three_arcs_bound_an_octant_of_a_sphere() {
        // three quarter circles of radius 10 (rational) meeting round a loop
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let quarter = |a: [f64; 3], corner: [f64; 3], b: [f64; 3]| Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [a[0], a[1], a[2], 1.0],
                [corner[0] * w, corner[1] * w, corner[2] * w, w],
                [b[0], b[1], b[2], 1.0],
            ],
        };
        let (x, y, z) = ([10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]);
        let arcs = [
            quarter(x, [10.0, 10.0, 0.0], y),
            quarter(y, [0.0, 10.0, 10.0], z),
            quarter(z, [10.0, 0.0, 10.0], x),
        ];
        let sheet = boundary(&arcs).unwrap();
        assert_eq!(sheet.faces.len(), 1);
        // every side's point is on the sphere the arcs lie on
        for i in 0..=8 {
            for q in sides_at(&sheet.faces[0], f64::from(i) / 8.0) {
                let r = q.iter().map(|x| x * x).sum::<f64>().sqrt();
                assert!((r - 10.0).abs() < 1e-9, "{q:?} at {r}");
            }
        }
    }

    #[test]
    fn a_ruled_surface_has_its_two_curves_as_sides() {
        let a = bulge([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0);
        let (b0, b1) = ([0.0, 5.0, 3.0], [10.0, 5.0, 8.0]);
        let check = |sheet: &Record, from: [f64; 3], to: [f64; 3]| {
            assert_eq!(sheet.faces.len(), 1);
            let face = &sheet.faces[0];
            for i in 0..=8 {
                let s = f64::from(i) / 8.0;
                // a at t = 0, b at t = 1, at the same fraction s
                assert!(near(at(face, s, 0.0), on(&a, s), 1e-9), "a at {s}");
                assert!(near(at(face, s, 1.0), lerp(from, to, s), 1e-9), "b at {s}");
                // straight between them
                let mid = lerp(on(&a, s), lerp(from, to, s), 0.5);
                assert!(near(at(face, s, 0.5), mid, 1e-9), "ruling at {s}");
            }
        };
        check(&ruled(&a, &line(b0, b1), false).unwrap(), b0, b1);
        // reversed: b's end is joined to a's start
        check(&ruled(&a, &line(b0, b1), true).unwrap(), b1, b0);
    }

    #[test]
    fn curves_that_do_not_meet_are_refused_with_the_gap() {
        let curves = [
            line(P[0], P[1]),
            line(P[1], P[2]),
            line(P[2], [0.0, 10.0, 1.0]),
            line(P[3], P[0]),
        ];
        match boundary(&curves) {
            Err(Error::BoundaryGap { join, gap }) => {
                assert_eq!(join, 2);
                assert!((gap - 1.0).abs() < 1e-12, "{gap}");
            }
            other => panic!("{other:?}"),
        }
        // the last does not come back to the first
        let open = [
            line(P[0], P[1]),
            line(P[1], P[2]),
            line(P[2], P[3]),
            line(P[3], [0.0, 2.0, 0.0]),
        ];
        match boundary(&open) {
            Err(Error::BoundaryGap { join, gap }) => {
                assert_eq!(join, 3);
                assert!((gap - 2.0).abs() < 1e-12, "{gap}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn too_few_curves_and_circles_are_refused_and_five_fill() {
        assert_eq!(
            boundary(&[line(P[0], P[1]), line(P[1], P[0])]),
            Err(Error::Argument)
        );
        let corners = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [12.0, 8.0, 0.0],
            [5.0, 12.0, 0.0],
            [-2.0, 8.0, 0.0],
        ];
        let pentagon: Vec<Curve> = (0..5)
            .map(|i| line(corners[i], corners[(i + 1) % 5]))
            .collect();
        // five curves: the n-sided fill, five faces
        assert_eq!(boundary(&pentagon).unwrap().faces.len(), 5);
        let circle = Curve::Circle {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 5.0,
        };
        assert_eq!(
            ruled(&circle, &line(P[0], P[1]), false),
            Err(Error::Argument)
        );
    }

    /// The corners of a regular pentagon of radius 10 about the z axis, at height `z(x, y)`.
    fn pentagon(z: impl Fn(f64, f64) -> f64) -> Vec<[f64; 3]> {
        (0..5)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 5.0;
                let (x, y) = (10.0 * det::cos(a), 10.0 * det::sin(a));
                [x, y, z(x, y)]
            })
            .collect()
    }

    #[test]
    fn a_regular_pentagon_of_lines_fills_flat() {
        let p = pentagon(|_, _| 0.0);
        let sides: Vec<Curve> = (0..5).map(|i| line(p[i], p[(i + 1) % 5])).collect();
        let (sheet, bound) = n_sided(&sides).unwrap();
        assert!(bound <= 1e-9, "{bound}");
        assert_eq!(sheet.faces.len(), 5);
        // five faces round a centre, stitched along the five inner curves
        assert_eq!(sheet.edges.iter().filter(|e| e.uses.len() == 2).count(), 5);
        // planar data, planar faces: every point of every face in z = 0
        for face in &sheet.faces {
            for (s, t) in [(0.0, 0.0), (0.3, 0.6), (1.0, 0.5), (0.5, 1.0)] {
                assert!(at(face, s, t)[2].abs() < 1e-9);
            }
        }
    }

    #[test]
    fn five_splines_on_a_saddle_bound_their_patch() {
        // each side a cubic whose control points lie on z = x y / 50 at thirds of the chord
        let z = |x: f64, y: f64| x * y / 50.0;
        let p = pentagon(z);
        let sides: Vec<Curve> = (0..5)
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % 5]);
                let third = |t: f64| {
                    let (x, y) = (a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]));
                    [x, y, z(x, y)]
                };
                Curve::Spline {
                    knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                    points: vec![a, third(1.0 / 3.0), third(2.0 / 3.0), b],
                }
            })
            .collect();
        let (sheet, bound) = n_sided(&sides).unwrap();
        assert!(bound <= 1e-6, "{bound}");
        assert_eq!(sheet.faces.len(), 5);
        // the corners are vertices of the sheet: its boundary runs through them
        for corner in &p {
            assert!(
                sheet.vertices.iter().any(|v| near(v.point, *corner, 1e-6)),
                "{corner:?}"
            );
        }
    }

    #[test]
    fn five_arcs_on_a_sphere_are_refused() {
        // five arcs of the circle z = 6 on the sphere of radius 10 (radius 8), as rational
        // quadratics
        let half = std::f64::consts::PI / 5.0;
        let w = det::cos(half);
        let arcs: Vec<Curve> = (0..5)
            .map(|i| {
                let a = 2.0 * half * f64::from(i);
                let on = |t: f64, r: f64| [r * det::cos(t), r * det::sin(t), 6.0];
                let (s, m, e) = (on(a, 8.0), on(a + half, 8.0 / w), on(a + 2.0 * half, 8.0));
                Curve::RationalSpline {
                    knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    homogeneous: vec![
                        [s[0], s[1], s[2], 1.0],
                        [m[0] * w, m[1] * w, m[2] * w, w],
                        [e[0], e[1], e[2], 1.0],
                    ],
                }
            })
            .collect();
        assert!(matches!(n_sided(&arcs), Err(Error::Unsupported(_))));
    }

    /// #32979: a sheared parallelogram sliver of 1000 mm length and 0.001 mm width (area
    /// 1 mm²) has corner derivatives ~5.7e-5° apart, inside both `EFF_ZERO_DEG` and
    /// `ANG_TOL_DEG`, yet spans 100× `ZONE_TOL_3D` across the strip.
    ///
    /// - `sweep::loft_sheet` at degree 1 (which failed on `main` when `is_degenerate_curve`
    ///   rejected the sliver) now builds a valid planar one-face sheet of area 1 mm² passing
    ///   `Body::check(CheckLevel::All)`.
    /// - `surface::ruled` keeps refusing the sheared B-spline sheet because its corners fail
    ///   `SmSurface::Test #1` (flat corner within `ANG_TOL_DEG`), rather than returning a body
    ///   that the validity check rejects.
    /// - A truly collapsed sliver (width 1e-8 mm <= `ZONE_TOL_3D / 10`) is still refused.
    #[test]
    fn issue_32979_sheared_sliver_loft_sheet_builds_and_ruled_refuses_flat_corners() {
        let loft_a = crate::sweep::Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [1000.0, 0.0, 0.0],
        };
        let loft_b = crate::sweep::Curve::Line {
            start: [1000.0, 0.001, 0.0],
            end: [2000.0, 0.001, 0.0],
        };
        let (loft_body, _) = crate::sweep::loft_sheet(&[vec![loft_a.clone()], vec![loft_b]], 1)
            .expect("degree-1 loft_sheet sliver of 1 mm² must build");
        let loft_report = loft_body.check(crate::CheckLevel::All).unwrap();
        assert!(
            loft_report.is_valid(),
            "loft_sheet sliver must pass CheckLevel::All: {}",
            loft_report.text
        );
        let loft_area = loft_body.area(1e-9).unwrap();
        assert!(
            (loft_area - 1.0).abs() < 1e-9,
            "loft_sheet sliver area {loft_area}"
        );

        let a = line([0.0, 0.0, 0.0], [1000.0, 0.0, 0.0]);
        let b = line([1000.0, 0.001, 0.0], [2000.0, 0.001, 0.0]);
        assert!(
            matches!(
                ruled(&a, &b, false),
                Err(Error::Refused {
                    operation: "surface::ruled",
                    reason: "ruled surface has a flat corner",
                })
            ),
            "ruled must refuse a B-spline sliver whose corners fail flat-corner check"
        );

        let collapsed_b = crate::sweep::Curve::Line {
            start: [1000.0, 1.0e-8, 0.0],
            end: [2000.0, 1.0e-8, 0.0],
        };
        assert!(
            crate::sweep::loft_sheet(&[vec![loft_a], vec![collapsed_b]], 1).is_err(),
            "loft_sheet of a sliver collapsed to 1e-8 mm width must still be refused"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
