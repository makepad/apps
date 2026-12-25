
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NlSurface;

    /// A B-spline surface of degrees `p`, `q` over the knot vectors `ku`, `kv` with
    /// the (non-rational) control points `pts` (row `i` = u).
    fn bspline(p: usize, q: usize, ku: &[f64], kv: &[f64], pts: &[[f64; 3]]) -> Surface {
        let nu = ku.len() - p - 1;
        let nv = kv.len() - q - 1;
        let net = (0..nu)
            .map(|i| {
                (0..nv)
                    .map(|j| {
                        let c = pts[i * nv + j];
                        CPoint::new(c[0], c[1], c[2], NOW)
                    })
                    .collect()
            })
            .collect();
        let nurb = NlSurface::new(net, p, q, ku.to_vec(), kv.to_vec()).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The biquadratic Bezier patch with the 3 x 3 control points `pts` (row `i` = u).
    fn biquadratic(pts: &[[f64; 3]; 9]) -> BSplineSurface {
        let k = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let c = pts[i * 3 + j];
                        CPoint::new(c[0], c[1], c[2], NOW)
                    })
                    .collect()
            })
            .collect();
        let nurb = NlSurface::new(net, 2, 2, k.to_vec(), k.to_vec()).unwrap();
        BSplineSurface::from_nurb(nurb, false)
    }

    /// #33735 entry 128: whether an interior row of control points is degenerate
    /// depends on the row's extent, not on where the row sits. Collapsed rows far
    /// from the origin that make an iso line a point are degenerate; a row spanning more than `tol` is not, even
    /// when every coordinate in it is within `tol` of zero.
    #[test]
    fn degenerate_control_point_row_ignores_placement() {
        let tol = 1e-3;

        // Interior rows (u indices 1 and 2, the support of the quadratic's interior
        // knot) collapsed onto one point at (1000, 1000, 1000): the iso line there is
        // that point.
        let c = 1000.0;
        let far = quadratic_rows(&[
            [
                [c - 10.0, c - 10.0, c],
                [c - 10.0, c, c],
                [c - 10.0, c + 10.0, c],
            ],
            [[c, c, c]; 3],
            [[c, c, c]; 3],
            [
                [c + 10.0, c - 10.0, c],
                [c + 10.0, c, c],
                [c + 10.0, c + 10.0, c],
            ],
        ]);
        assert!(has_degenerate_control_point_row(&far, tol).unwrap());

        // A small net around the origin: the interior row and column each span
        // 1.8 * tol, every coordinate is within 0.9 * tol of zero.
        let d = 0.9 * tol;
        let mut small = [[0.0; 3]; 9];
        for i in 0..3 {
            for j in 0..3 {
                small[i * 3 + j] = [d * (j as f64 - 1.0), d * (i as f64 - 1.0), 0.0];
            }
        }
        assert!(!has_degenerate_control_point_row(&biquadratic(&small), tol).unwrap());
    }

    /// The quadratic-by-quadratic patch with the control rows `rows` (each 3 points
    /// across v), clamped uniform knots along u.
    fn quadratic_rows(rows: &[[[f64; 3]; 3]]) -> BSplineSurface {
        let spans = rows.len() - 2;
        let mut ku = vec![0.0; 3];
        ku.extend((1..spans).map(|s| s as f64 / spans as f64));
        ku.extend([1.0; 3]);
        quadratic_rows_knots(rows, ku)
    }

    /// [`quadratic_rows`] with the knots `ku` along u.
    fn quadratic_rows_knots(rows: &[[[f64; 3]; 3]], ku: Vec<f64>) -> BSplineSurface {
        let kv = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| CPoint::new(c[0], c[1], c[2], NOW))
                    .collect()
            })
            .collect();
        let nurb = NlSurface::new(net, 2, 2, ku, kv).unwrap();
        BSplineSurface::from_nurb(nurb, false)
    }

    /// A row collapsed beside a pole row is the pole's fan, not a degenerate row: the
    /// horn torus's quarter tube from its outer top to where it touches the axis (major
    /// = minor = 1, axis z through the origin, the sweep a quarter turn about it) has
    /// its pole row on the axis at the origin and its middle row, the tube's tangent
    /// control point, on the axis at (0, 0, 1). The swept turns of a round about a boss
    /// are such tori. A run of collapsed rows through a whole span (here the first
    /// three of four rows of a quadratic) leaves that span a curve, and stays
    /// degenerate; so does a collapsed row the surface passes through (at a knot of
    /// multiplicity equal to the degree).
    #[test]
    fn a_pole_fan_is_not_a_degenerate_row() {
        let tol = 1e-6;
        // rows: the tube's top (ρ = 1, h = 1), its tangent point on the axis (0, 1),
        // the pole (0, 0); across each, a quarter circle of radius ρ about z
        let ring = |rho: f64, h: f64| [[rho, 0.0, h], [rho, rho, h], [0.0, rho, h]];
        let horn_quarter = quadratic_rows(&[ring(1.0, 1.0), ring(0.0, 1.0), ring(0.0, 0.0)]);
        assert!(!has_degenerate_control_point_row(&horn_quarter, tol).unwrap());
        // the same tube run the other way: the pole row first
        let from_pole = quadratic_rows(&[ring(0.0, 0.0), ring(0.0, 1.0), ring(1.0, 1.0)]);
        assert!(!has_degenerate_control_point_row(&from_pole, tol).unwrap());
        // three collapsed rows of a quadratic: the first span is a curve
        let span = quadratic_rows(&[
            ring(0.0, 0.0),
            ring(0.0, 1.0),
            ring(0.0, 2.0),
            ring(1.0, 3.0),
        ]);
        assert!(has_degenerate_control_point_row(&span, tol).unwrap());
        // a collapsed row the surface passes through (a double knot of a quadratic
        // there): the surface pinches to a point between two rings
        let pinched = quadratic_rows_knots(
            &[
                ring(1.0, 0.0),
                ring(0.0, 1.0),
                ring(0.0, 2.0),
                ring(1.0, 3.0),
                ring(1.0, 4.0),
            ],
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
        );
        assert!(has_degenerate_control_point_row(&pinched, tol).unwrap());
    }

    /// A collapsed middle row of a single quadratic span is not a degenerate row: the
    /// quadratic loft through the circles of radius 20, 10, 20 at z = 0, 20, 40 (the
    /// kernel rig's ladder case `007-loft-three-circles`) interpolates its middle
    /// section, so its middle control row is `2 C(1/2) - (C(0) + C(1)) / 2`: every
    /// point of it at (0, 0, 20), on the axis, while each section is a circle of
    /// radius `r(t) = 20 (1 - t)^2 + 20 t^2 >= 10`. No iso line of the surface is a
    /// point, so the surface is regular; the row only steers it. Away from the origin,
    /// as here, upstream's check (the box's largest coordinate) passed it too.
    #[test]
    fn a_collapsed_row_inside_a_span_is_not_degenerate() {
        let tol = ZONE_TOL_3D / 10.0;
        let ring = |rho: f64, h: f64| [[rho, 0.0, h], [rho, rho, h], [0.0, rho, h]];
        let waist = quadratic_rows(&[ring(20.0, 0.0), ring(0.0, 20.0), ring(20.0, 40.0)]);
        assert!(!has_degenerate_control_point_row(&waist, tol).unwrap());
    }

    /// The B-spline surface of degrees `p`, `q` over the knots `ku`, `kv` with the
    /// control rows `rows` (row `i` = u, each across v).
    fn net_surface(
        p: usize,
        q: usize,
        ku: &[f64],
        kv: &[f64],
        rows: &[Vec<[f64; 3]>],
    ) -> BSplineSurface {
        let net = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| CPoint::new(c[0], c[1], c[2], NOW))
                    .collect()
            })
            .collect();
        let nurb = NlSurface::new(net, p, q, ku.to_vec(), kv.to_vec()).unwrap();
        BSplineSurface::from_nurb(nurb, false)
    }

    /// #34157: every interior row and column is read, not only the first row. The
    /// scan stopped at the first row that was not collapsed, so a pinch further on, or
    /// across the columns, was never seen.
    #[test]
    fn a_degenerate_row_past_the_first_or_a_column_is_found() {
        let tol = 1e-6;
        let ring = |rho: f64, h: f64| vec![[rho, 0.0, h], [rho, rho, h], [0.0, rho, h]];
        let ku = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        let k3 = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

        // the surface pinches to a point at its double knot, through row 2; row 1 is
        // a ring
        let pinched_row = net_surface(
            2,
            2,
            &ku,
            &k3,
            &[
                ring(1.0, 0.0),
                ring(1.0, 1.0),
                ring(0.0, 2.0),
                ring(1.0, 3.0),
                ring(1.0, 4.0),
            ],
        );
        assert!(has_degenerate_control_point_row(&pinched_row, tol).unwrap());

        // the same pinch across v: column 2 collapsed onto (2, 0, 0), each row dipping
        // to it, so no interior row is collapsed
        let width = [1.0, 1.0, 0.0, 1.0, 1.0];
        let rows: Vec<Vec<[f64; 3]>> = (0..3)
            .map(|i| {
                (0..5)
                    .map(|j| [j as f64, f64::from(i) * width[j], 0.0])
                    .collect()
            })
            .collect();
        let pinched_column = net_surface(2, 2, &k3, &ku, &rows);
        assert!(has_degenerate_control_point_row(&pinched_column, tol).unwrap());

        // a plain grid with the same knots has no degenerate row or column
        let rows: Vec<Vec<[f64; 3]>> = (0..5)
            .map(|i| (0..5).map(|j| [f64::from(j), f64::from(i), 0.0]).collect())
            .collect();
        let grid = net_surface(2, 2, &ku, &ku, &rows);
        assert!(!has_degenerate_control_point_row(&grid, tol).unwrap());
    }

    /// A rational net of lines across the knots `knots` (degree `degree`), each line 3
    /// points along a single quadratic span: line `l` is `lines[l] = (x, collapsed, w)`,
    /// its points (x, 0, 0) when `collapsed`, else (x, k, 0) for point `k`, with the
    /// weights `w`, the whole net moved by `offset`. `transpose` makes the lines rows
    /// instead of columns.
    fn rational_lines(
        degree: usize,
        knots: &[f64],
        lines: &[(f64, bool, [f64; 3])],
        offset: [f64; 3],
        transpose: bool,
    ) -> BSplineSurface {
        let k3 = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let point = |k: usize, l: usize| {
            let (x, collapsed, w) = lines[l];
            let y = if collapsed { 0.0 } else { k as f64 };
            let p = [x + offset[0], y + offset[1], offset[2]];
            CPoint::new(p[0] * w[k], p[1] * w[k], p[2] * w[k], w[k])
        };
        let (rows, cols) = if transpose {
            (lines.len(), 3)
        } else {
            (3, lines.len())
        };
        let net = (0..rows)
            .map(|r| {
                (0..cols)
                    .map(|c| if transpose { point(c, r) } else { point(r, c) })
                    .collect()
            })
            .collect();
        let nurb = if transpose {
            NlSurface::new(net, degree, 2, knots.to_vec(), k3.to_vec())
        } else {
            NlSurface::new(net, 2, degree, k3.to_vec(), knots.to_vec())
        };
        BSplineSurface::from_nurb(nurb.unwrap(), false)
    }

    /// Collapsed support lines make the iso line a point only when its control points
    /// `C_k = sum_l N_l w_(k,l) P_l / sum_l N_l w_(k,l)` coincide. A quadratic with a
    /// simple knot at 1/2 (basis values 1/2, 1/2 there), its lines 1 and 2 collapsed onto
    /// (1, 0, 0) and (2, 0, 0), line 2's weights `w`: `x_k = (1 + 2 w_k) / (1 + w_k)`.
    /// Weights 1, 2, 3 give 1.5, 5/3, 1.75, a segment, and the surface is regular there;
    /// weights 2, 2, 2 give 5/3 throughout, a point; lines collapsed onto one point make a
    /// point whatever their weights. A cubic with a simple knot at 1/2 (basis values `a`,
    /// `b`, `a`), its lines 1, 2, 3 collapsed onto x = 0, 1, 2 with weights `1 + k`, 1,
    /// `1 + k`: `x_k = (b + 2 a (1 + k)) / (2 a (1 + k) + b) = 1`, a point, though the
    /// points differ and the weight profiles are not proportional (`a = 1/4`, `b = 1/2`).
    /// Line 3 moved to `2 + d` spreads the `x_k` by `d / 8`: 4 tol is not a point,
    /// tol / 4 is. Moved by (1e6, -1e6, 1e6) (every coordinate an integer, so exact; far
    /// inside `limits::MAX_COORDINATE_MAGNITUDE`, 1e150), the verdicts stay: the cubic's
    /// rounding margin there is 29 EPSILON 1e6, about 6.4e-9, under a hundredth of tol.
    /// Moved by (1e9, -1e9, 1e9) the margin is about 6.4e-6, past tol: the collapse can no
    /// longer be certified, and the surface is not called degenerate.
    #[test]
    fn collapsed_lines_with_unlike_weights_are_not_a_degenerate_row() {
        let tol = 1e-6;
        let quadratic = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let cubic = [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let one = [1.0; 3];
        let rising = [1.0, 2.0, 3.0];
        // (as columns, as rows)
        let far = [1e6, -1e6, 1e6];
        let moved =
            |degree: usize, knots: &[f64], lines: &[(f64, bool, [f64; 3])], offset: [f64; 3]| {
                [false, true].map(|transpose| {
                    let s = rational_lines(degree, knots, lines, offset, transpose);
                    has_degenerate_control_point_row(&s, tol).unwrap()
                })
            };
        let verdicts = |degree: usize, knots: &[f64], lines: &[(f64, bool, [f64; 3])]| {
            moved(degree, knots, lines, [0.0; 3])
        };
        let two_lines = |x2: f64, w2: [f64; 3]| {
            [
                (0.0, false, one),
                (1.0, true, one),
                (x2, true, w2),
                (3.0, false, one),
            ]
        };
        let two = |x2: f64, w2: [f64; 3]| verdicts(2, &quadratic, &two_lines(x2, w2));
        assert_eq!(two(2.0, rising), [false, false], "a segment");
        assert_eq!(two(2.0, [2.0; 3]), [true, true], "proportional weights");
        assert_eq!(two(1.0, rising), [true, true], "one point");
        let three_lines = |x3: f64| {
            [
                (-1.0, false, one),
                (0.0, true, rising),
                (1.0, true, one),
                (x3, true, rising),
                (3.0, false, one),
            ]
        };
        let three = |x3: f64| verdicts(3, &cubic, &three_lines(x3));
        assert_eq!(three(2.0), [true, true], "three lines, balanced weights");
        assert_eq!(three(2.0 + 32.0 * tol), [false, false], "spread 4 tol");
        assert_eq!(three(2.0 + 2.0 * tol), [true, true], "spread tol / 4");
        assert_eq!(
            moved(3, &cubic, &three_lines(2.0), far),
            [true, true],
            "three lines, far from the origin"
        );
        assert_eq!(
            moved(3, &cubic, &three_lines(2.0), [1e9, -1e9, 1e9]),
            [false, false],
            "three lines, too far from the origin to certify"
        );
        assert_eq!(
            moved(2, &quadratic, &two_lines(2.0, rising), far),
            [false, false],
            "a segment, far from the origin"
        );
    }

    use crate::curve::curve::Curve;
    use crate::curve::ellipse::{Ellipse, EllipseOptions};
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::nurbs::b_spline_curve::p2::ControlPointForm;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::surface::sphere::SphereOptions;
    use crate::surface::torus::TorusOptions;

    const O: Vec3 = Vec3::new(0.0, 0.0, 0.0);
    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    /// Runs the check at `level` and returns its result and the failed reports as
    /// `(reporting type, test number, name, message)`.
    fn failures(s: &Surface, level: u8) -> (bool, Vec<(i64, u64, &'static str, String)>) {
        let k = Kernel::default();
        let mut list = AssertArray::new();
        let ok = s
            .assert_valid(&k, Some(&mut list), level, ObjectKey(1))
            .unwrap();
        let failed = list
            .reports()
            .iter()
            .filter(|r| !r.ok)
            .map(|r| {
                let msg = r.message.as_deref().unwrap_or_default().to_string();
                (r.reporting_type, r.test_index, r.name, msg)
            })
            .collect();
        (ok, failed)
    }

    fn assert_clean(s: &Surface) {
        for level in [0, 1, 2, LEVEL_GIVEN] {
            assert_eq!(failures(s, level), (true, vec![]), "level {level}");
        }
    }

    fn expect(s: &Surface, level: u8, want: &[(i64, u64, &str, &str)]) {
        let (ok, got) = failures(s, level);
        assert!(!ok);
        let got: Vec<_> = got
            .iter()
            .map(|(t, i, n, m)| (*t, *i, *n, m.as_str()))
            .collect();
        assert_eq!(got, want);
    }

    /// The same surface with its NURB form built (`MakeNurb`), so the `SmSurface` and
    /// `SmBSplineSurface` checks run too (a plane builds a temporary one for them anyway).
    fn with_nurb(s: Surface) -> Surface {
        if !matches!(s.kind(), SurfaceKind::Plane(_)) {
            s.kind_with_nurb(&Kernel::default()).unwrap();
        }
        s
    }

    fn plane(su: f64) -> Surface {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        Surface::from(Plane::new(O, X, Y, Vec2::new(su, 1.0), &d))
    }

    fn cylinder() -> Surface {
        Surface::from(Cone::new_cylinder_bounded(
            O, X, Y, 2.0, 0.0, 360.0, 3.0, false, false, false,
        ))
    }

    fn cone(bot: f64) -> Surface {
        Surface::from(Cone::new_bounded(
            O, X, Y, bot, 1.0, 0.0, 360.0, 3.0, false, false, false,
        ))
    }

    fn sphere() -> Surface {
        let d = Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0);
        let opts = SphereOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        Surface::from(Sphere::new(&Kernel::default(), O, X, Y, d, 2.0, opts).unwrap())
    }

    fn torus() -> Surface {
        let d = Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0);
        let opts = TorusOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        Surface::from(Torus::new(&Kernel::default(), O, X, Y, d, 5.0, 1.0, opts).unwrap())
    }

    /// A surface of revolution about z of the line segment `a`-`b`.
    fn revolution(a: [f64; 3], b: [f64; 3]) -> Surface {
        let k = Kernel::default();
        let pts = vec![
            CPoint::new(a[0], a[1], a[2], NOW),
            CPoint::new(b[0], b[1], b[2], NOW),
        ];
        let line = NlCurve::new(pts, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(line, 3, false));
        let d = Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0);
        Surface::from(SurfOfRevolution::new(&k, gen, O, X, Y, d, false).unwrap())
    }

    /// A bicubic patch over a 4 x 4 wavy grid.
    fn bicubic_points() -> Vec<[f64; 3]> {
        let mut pts = Vec::new();
        for i in 0..4 {
            for j in 0..4 {
                pts.push([f64::from(i), f64::from(j), 0.1 * f64::from((i * 3 + j) % 4)]);
            }
        }
        pts
    }

    const BEZ3: [f64; 8] = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];

    #[test]
    fn valid_surfaces_pass_at_every_level() {
        assert_clean(&bspline(3, 3, &BEZ3, &BEZ3, &bicubic_points()));
        for s in [
            plane(1.0),
            cylinder(),
            cone(2.0),
            sphere(),
            torus(),
            revolution([2.0, 0.0, 0.0], [3.0, 0.0, 2.0]),
        ] {
            assert_clean(&s);
            assert_clean(&with_nurb(s));
        }
    }

    #[test]
    fn b_spline_knot_multiplicity_above_degree() {
        // degree 1 in u with the interior knot 0.5 twice
        let mut pts = Vec::new();
        for i in 0..4 {
            for j in 0..2 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        let s = bspline(
            1,
            1,
            &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            &[0.0, 0.0, 1.0, 1.0],
            &pts,
        );
        expect(
            &s,
            2,
            &[(
                B_SPLINE_SURFACE_TYPE,
                1,
                "Bad Knot Multiplicity",
                "SmBSplineSurface Knot multiplicity greater than surface degree",
            )],
        );
    }

    #[test]
    fn b_spline_internal_pole() {
        // the middle row of a degree-1 (u) net collapsed to one point at a C0 knot
        let mut pts = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        for p in pts.iter_mut().skip(3).take(3) {
            *p = [1.0, 1.0, 1.0];
        }
        let s = bspline(
            1,
            2,
            &[0.0, 0.0, 0.5, 1.0, 1.0],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &pts,
        );
        expect(
            &s,
            2,
            &[
                (
                    SURFACE_TYPE,
                    4,
                    "Bad Surf Discontinuity",
                    "Surface sampled IsoLine contains a G1 or C0 discontinuity across a Knot Value",
                ),
                (
                    B_SPLINE_SURFACE_TYPE,
                    2,
                    "Bad Internal Pole",
                    "SmBSplineSurface has an Internal pole caused by combinations of coincident CPts",
                ),
            ],
        );
    }

    /// The failed reports' (class, test) of `s` at level 0 on kernel `k`.
    fn failed_tests(k: &Kernel, s: &Surface) -> (bool, Vec<(i64, u64)>) {
        let mut list = AssertArray::new();
        let ok = s.assert_valid(k, Some(&mut list), 0, ObjectKey(1)).unwrap();
        let failed = list
            .reports()
            .iter()
            .filter(|r| !r.ok)
            .map(|r| (r.reporting_type, r.test_index))
            .collect();
        (ok, failed)
    }

    fn torus_over(v0: f64, v1: f64, major: f64, minor: f64) -> Surface {
        let d = Extent2d::from_bounds(0.0, v0, 360.0, v1);
        let opts = TorusOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        Surface::from(Torus::new(&Kernel::default(), O, X, Y, d, major, minor, opts).unwrap())
    }

    /// WR-538 (the fork's tangency-labs/smlib@0cd9d08, #482): a torus whose V interval
    /// runs past a turn. Upstream tests the U interval twice and never the V one; the V
    /// test (4) fails.
    #[test]
    fn wr_538_torus_check_reads_its_v_interval() {
        let s = torus_over(0.0, 400.0, 5.0, 1.0);
        let k = Kernel::default();
        let (ok, fixed) = failed_tests(&k, &s);
        assert!(!ok);
        assert!(fixed.contains(&(TORUS_TYPE, 4)), "{fixed:?}");
        assert!(!fixed.contains(&(TORUS_TYPE, 3)), "{fixed:?}");
    }

    /// WR-539 (the fork's tangency-labs/smlib@daba678): the spindle torus R 1, r 2 has its
    /// apexes at V = +-120. Upstream fails every spindle torus with a whole turn of U and
    /// reports nothing; here V [0, 360] reports test 5 and the outer sheet V [-120, 120]
    /// passes.
    #[test]
    fn wr_539_spindle_torus_reports_an_apex_inside() {
        let whole = torus_over(0.0, 360.0, 1.0, 2.0);
        let outer = torus_over(-120.0, 120.0, 1.0, 2.0);
        let k = Kernel::default();
        let (ok, fixed) = failed_tests(&k, &whole);
        assert!(!ok);
        assert!(fixed.contains(&(TORUS_TYPE, 5)), "{fixed:?}");
        let (_, outer_fixed) = failed_tests(&k, &outer);
        assert!(!outer_fixed.contains(&(TORUS_TYPE, 5)), "{outer_fixed:?}");
        // the class's table stays upstream's five checks (SM_GetAssertLabelList)
        assert_eq!(assert_label_list(TORUS_TYPE, 0).len(), 5);
    }

    /// tangency-labs/solidcore#1515 (WR-505): a horn torus (major radius = minor radius)
    /// touches its axis, where the corner rows of its NURB coincide. Upstream's
    /// `HasInternalPole` tests one row one step too far at each repeated knot and reports
    /// a pole there; testing the row through the knot finds none.
    #[test]
    fn issue_1515_horn_torus_has_no_internal_pole() {
        use crate::geom::axis2_placement::Axis2Placement;

        // the tube runs from the inner pole (-180 degrees) once round, so the pole is the
        // NURB's boundary and its corner rows are the ones on the axis
        let d = Extent2d::from_bounds(0.0, -180.0, 360.0, 180.0);
        let horn = |k: &Kernel| {
            let opts = TorusOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            };
            let t =
                Torus::create_canonical(k, &Axis2Placement::default(), 5.0, 5.0, opts, Some(&d))
                    .unwrap();
            let s = Surface::from(t);
            let part = make_nurb(k, &s).unwrap().unwrap();
            has_internal_pole(k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
        };

        let k = Kernel::default();
        assert!(!horn(&k), "no internal pole on the horn torus");
    }

    /// A real pole at a double knot (row 2 of a 5 x 3 net, collapsed to one point at the
    /// knot 0.5) is found. Upstream tests the corner row one step further
    /// (row 3) at that knot, so it misses the pole (WR-505, #1515).
    #[test]
    fn issue_1515_real_pole_at_a_double_knot_is_found() {
        let mut pts = Vec::new();
        for i in 0..5 {
            for j in 0..3 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        for p in pts.iter_mut().skip(6).take(3) {
            *p = [2.0, 1.0, 1.0];
        }
        let s = bspline(
            2,
            2,
            &[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &pts,
        );
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        assert!(
            has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap(),
            "the pole at the double knot is found"
        );
    }

    /// The goldens' `ovf0263` net (degree 3 by 1, 5 x 5): its V knot 0.25 is repeated 3
    /// times, more than degree + 1, so the walk has no row to compare there. The knot is
    /// skipped (no pole is reported without a coincidence test), test 1 reports the
    /// multiplicity, and upstream's row index (one past the net) is not read. With no
    /// pole, test 5 then runs, as in upstream's order. The test proves only the pole skip.
    #[test]
    fn a_knot_repeated_past_degree_plus_one_is_not_a_pole() {
        let xs = [
            0.619_092_368_149_524_5,
            0.773_865_460_186_905_6,
            0.928_638_552_224_286_8,
            1.083_411_644_261_668,
            0.619_092_368_149_524_5,
        ];
        let ys = [
            0.309_546_184_074_762_25,
            0.464_319_276_112_143_4,
            0.619_092_368_149_524_5,
            0.773_865_460_186_905_6,
            0.928_638_552_224_286_8,
        ];
        let zs = [
            [
                -0.069_466_878_423_028_26,
                -0.158_859_253_527_507_32,
                -0.057_906_515_715_139_88,
                0.164_432_402_001_120_6,
                -0.185_682_426_738_735_83,
            ],
            [
                -0.141_088_819_553_874_67,
                0.091_056_928_588_417_02,
                0.148_379_971_858_609_74,
                -0.017_864_641_637_210_046,
                0.102_006_149_419_652_04,
            ],
            [
                0.057_604_537_359_578_44,
                0.037_936_554_061_692_315,
                0.178_585_131_715_707_3,
                -0.057_522_390_266_957_63,
                -0.143_358_338_095_772_42,
            ],
            [
                0.025_494_854_024_519_058,
                -0.147_183_825_340_435_34,
                0.148_141_842_382_298_52,
                0.182_980_335_462_639_92,
                -0.091_400_093_294_920_9,
            ],
            [
                -0.069_466_878_423_028_26,
                -0.158_859_253_527_507_32,
                -0.057_906_515_715_139_88,
                0.164_432_402_001_120_6,
                -0.185_682_426_738_735_83,
            ],
        ];
        let mut pts = Vec::new();
        for (x, row) in xs.iter().zip(zs) {
            for (y, z) in ys.iter().zip(row) {
                pts.push([*x, *y, z]);
            }
        }
        let s = bspline(
            3,
            1,
            &[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0],
            &[0.0, 0.0, 0.25, 0.25, 0.25, 1.0, 1.0],
            &pts,
        );
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        assert!(!has_internal_pole(&k, &s, &part, 0.0).unwrap());
        let mut list = AssertArray::new();
        let ok = s
            .assert_valid(&k, Some(&mut list), 2, ObjectKey(1))
            .unwrap();
        let failed: Vec<_> = list
            .reports()
            .iter()
            .filter(|r| !r.ok)
            .map(|r| (r.reporting_type, r.test_index))
            .collect();
        assert!(!ok);
        // test 5 runs once no internal pole is found (upstream's order). Why it fails is
        // MEASURED, not asserted here: the net closes in U (its last U row repeats its first),
        // and test 5's 170-degree turn-back check trips only on the V = 4 column of poles,
        // at 172.9 degrees between P2->P3 and P3->P4
        assert_eq!(
            failed,
            [
                (SURFACE_TYPE, 4),
                (B_SPLINE_SURFACE_TYPE, 1),
                (B_SPLINE_SURFACE_TYPE, 5)
            ]
        );
    }

    /// The knots of a degree-2 direction with a full break at 0.5 (6 rows: the left piece's
    /// rows 0 to 2, the right piece's rows 3 to 5), and of a single degree-2 span (3 rows).
    const FULL_BREAK: [f64; 9] = [0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0];

    /// A degree 2 x 2 surface with a full break at u = 0.5 (`u_break`) or v = 0.5, on the
    /// grid `(i, j, 0)` of its 6 x 3 (or 3 x 6) net, after `edit` changes the net (indexed
    /// along the break's direction first).
    fn full_break(u_break: bool, edit: impl Fn(&mut [[f64; 3]], usize)) -> bool {
        let mut along: Vec<[f64; 3]> = Vec::new();
        for i in 0..6 {
            for j in 0..3 {
                along.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        edit(&mut along, 3);
        let s = if u_break {
            bspline(2, 2, &FULL_BREAK, &BEZ2, &along)
        } else {
            // transposed: net point (j, i) is along[i][j], with x and y swapped
            let mut pts = vec![[0.0; 3]; 18];
            for i in 0..6 {
                for j in 0..3 {
                    let p = along[i * 3 + j];
                    pts[j * 6 + i] = [p[1], p[0], p[2]];
                }
            }
            bspline(2, 2, &BEZ2, &FULL_BREAK, &pts)
        };
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
    }

    const BEZ2: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    /// #17028: a full break (multiplicity degree + 1) on a plain grid has no pole, along U
    /// or V. Each row is three distinct points, so no piece's iso line at the knot is a
    /// point. Before, the V walk compared no points there and reported one.
    #[test]
    fn a_full_break_on_a_plain_grid_is_not_a_pole() {
        assert!(!full_break(true, |_, _| {}));
        assert!(!full_break(false, |_, _| {}));
    }

    /// #17028: the right piece's rows 3 and 4 equal (each still three distinct points) is
    /// no pole: no row collapses.
    #[test]
    fn equal_rows_at_a_full_break_are_not_a_pole() {
        let copy_row = |pts: &mut [[f64; 3]], n: usize| {
            for j in 0..n {
                pts[4 * n + j] = pts[3 * n + j];
            }
        };
        assert!(!full_break(true, copy_row));
        assert!(!full_break(false, copy_row));
    }

    /// #17028: the left piece's end row (row 2) collapsed to one point makes that piece's
    /// iso line at u = 0.5 the point `sum N_j(v) P = P`, a pole inside the surface.
    /// Before, the walk never looked at that row.
    #[test]
    fn a_collapsed_left_end_row_at_a_full_break_is_a_pole() {
        let collapse = |pts: &mut [[f64; 3]], n: usize| {
            for j in 0..n {
                pts[2 * n + j] = [2.0, 1.0, 0.0];
            }
        };
        assert!(full_break(true, collapse));
        assert!(full_break(false, collapse));
    }

    /// #17028: the right piece's start row (row 3) collapsed to one point is a pole the
    /// same way.
    #[test]
    fn a_collapsed_right_start_row_at_a_full_break_is_a_pole() {
        let collapse = |pts: &mut [[f64; 3]], n: usize| {
            for j in 0..n {
                pts[3 * n + j] = [3.0, 1.0, 0.0];
            }
        };
        assert!(full_break(true, collapse));
        assert!(full_break(false, collapse));
    }

    /// The knots of a degree-2 direction with one simple interior knot at 0.5 (4 rows; at
    /// 0.5 only rows 1 and 2 have nonzero basis functions).
    const SIMPLE_KNOT: [f64; 7] = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];

    /// As [`full_break`] with a simple knot at 0.5 instead (a 4 x 3 or 3 x 4 net).
    fn simple_knot(u_break: bool, edit: impl Fn(&mut [[f64; 3]], usize)) -> bool {
        let mut along: Vec<[f64; 3]> = Vec::new();
        for i in 0..4 {
            for j in 0..3 {
                along.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        edit(&mut along, 3);
        let s = if u_break {
            bspline(2, 2, &SIMPLE_KNOT, &BEZ2, &along)
        } else {
            let mut pts = vec![[0.0; 3]; 12];
            for i in 0..4 {
                for j in 0..3 {
                    let p = along[i * 3 + j];
                    pts[j * 4 + i] = [p[1], p[0], p[2]];
                }
            }
            bspline(2, 2, &BEZ2, &SIMPLE_KNOT, &pts)
        };
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
    }

    /// Rows 1 and 2 (the two rows nonzero at the simple knot 0.5) collapsed to one point.
    fn collapse_simple_knot_rows(pts: &mut [[f64; 3]], n: usize) {
        for i in 1..3 {
            for j in 0..n {
                pts[i * n + j] = [1.5, 1.0, 0.0];
            }
        }
    }

    /// A simple knot on a plain grid is no pole, along U or V.
    #[test]
    fn a_simple_knot_on_a_plain_grid_is_not_a_pole() {
        assert!(!simple_knot(true, |_, _| {}));
        assert!(!simple_knot(false, |_, _| {}));
    }

    /// #17056 review: rows 1 and 2 collapsed to one point `P` make the iso line at the
    /// simple v knot 0.5 the point `(N_1 + N_2)(0.5) P = P`, a pole, and the V walk finds
    /// it. A singularity check at v = greville(2) = 0.75, off the knot line, would
    /// reject it despite the coincident active control points.
    #[test]
    fn a_collapsed_span_at_a_simple_v_knot_is_a_pole() {
        assert!(simple_knot(false, collapse_simple_knot_rows));
    }

    /// At the simple U knot, only rows 1 and 2 contribute, so the whole iso line
    /// equals their common point. The Greville parameter 0.75 is off that knot.
    #[test]
    fn a_collapsed_span_at_a_simple_u_knot_is_a_pole() {
        assert!(simple_knot(true, collapse_simple_knot_rows));
    }

    /// The #17056 review case: degree 2 by 4, one clamped span by the double knot 0.5
    /// (3 x 7 net). The columns nonzero at 0.5 are 2 to 4; all are `P` except row 0's
    /// columns 3 and 4, `Q` and `R`, not collinear with `P`. Row 0's point on the iso line
    /// at the knot is `N_2 P + N_3 Q + N_4 R != P`, so the iso line
    /// `N_0(u) C + (N_1 + N_2)(u) P` is no point and there is no pole. The patch loop used
    /// to skip each column's first point, `(0, 3)` and `(0, 4)`, and reported one.
    /// `u_break` transposes the net, so the knot is in U.
    fn first_points_differ(u_break: bool) -> bool {
        const DOUBLE4: [f64; 12] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut across: Vec<[f64; 3]> = Vec::new();
        for i in 0..3 {
            for j in 0..7 {
                across.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        for i in 0..3 {
            for j in 2..5 {
                across[i * 7 + j] = [1.0, 3.0, 0.0];
            }
        }
        across[3] = [0.0, 3.0, 1.0];
        across[4] = [0.0, 4.0, 2.0];
        let s = if u_break {
            let mut pts = vec![[0.0; 3]; 21];
            for i in 0..3 {
                for j in 0..7 {
                    let p = across[i * 7 + j];
                    pts[j * 3 + i] = [p[1], p[0], p[2]];
                }
            }
            bspline(4, 2, &DOUBLE4, &BEZ2, &pts)
        } else {
            bspline(2, 4, &BEZ2, &DOUBLE4, &across)
        };
        let k = Kernel::default();
        let part = make_nurb(&k, &s).unwrap().unwrap();
        has_internal_pole(&k, &s, &part, ZONE_TOL_3D / 10.0).unwrap()
    }

    /// #17056 review: a span whose rows agree except at their first points
    /// is no pole, along V or U.
    #[test]
    fn a_patch_whose_first_points_differ_is_not_a_pole() {
        assert!(!first_points_differ(false));
        assert!(!first_points_differ(true));
    }

    #[test]
    fn a_zero_control_line_stride_returns_invalid_input() {
        let net = ControlPointNet {
            u_count: 2,
            v_count: 0,
            points: Vec::new(),
            weights: Vec::new(),
        };
        assert!(matches!(
            advancing_control_lines(&net, false),
            Err(SolidError::InvalidInput {
                operation: OP,
                reason: "control line stride is zero",
            })
        ));
    }

    #[test]
    fn refinement_refuses_an_end_knot_and_preserves_other_errors() {
        let surface = bspline(3, 3, &BEZ3, &BEZ3, &bicubic_points());
        let mut part = make_nurb(&Kernel::default(), &surface)
            .unwrap()
            .unwrap()
            .into_owned();
        let direction = SurfParamType::V;
        assert!(!insert_refinement_knots(&mut part, direction, &[0.0]).unwrap());
        let expected = part.insert_knots(direction, &[]).unwrap_err();
        let error = insert_refinement_knots(&mut part, direction, &[]).unwrap_err();
        assert_eq!(
            error.root_cause().nurbs_failure(),
            Some(&NurbsFailure::Input)
        );
        assert_eq!(error, expected);
    }

    #[test]
    fn an_interior_control_line_turn_is_retained_in_either_direction() {
        let k = Kernel::default();
        for along_u in [false, true] {
            let (nu, nv) = if along_u { (4, 3) } else { (3, 4) };
            let mut points = Vec::new();
            for u in 0..nu {
                for v in 0..nv {
                    let (row, column) = if along_u { (v, u) } else { (u, v) };
                    // The central line turns through 171.4°, yet each step
                    // advances along its chord. Across it the turn is only 168.6°.
                    let z = match (row, column) {
                        (1, 1) => 10.0,
                        (1, 2) => -10.0,
                        _ => 0.0,
                    };
                    points.push([f64::from(u), f64::from(v), z]);
                }
            }
            let surface = if along_u {
                bspline(3, 2, &BEZ3, &BEZ2, &points)
            } else {
                bspline(2, 3, &BEZ2, &BEZ3, &points)
            };
            let part = make_nurb(&k, &surface).unwrap().unwrap();
            let net = part.control_point_net().unwrap();
            assert!(grid_has_non_monotonic_points_to_rounding(
                &net.points,
                net.v_count,
                false,
                false
            )
            .unwrap());
            assert!(!certify_monotone_net(&part, &net).unwrap());
        }
    }

    #[test]
    fn boundary_control_polygon_can_reverse_on_a_monotone_curve() {
        let k = Kernel::default();
        // In v the last row is a cubic. For the first polygon the derivative
        // has positive minimum at its middle. The second truly turns back.
        for (ys, valid) in [([0.0, 0.6, 0.4, 1.0], true), ([0.0, 2.0, -1.0, 1.0], false)] {
            let points: Vec<_> = [0.0, 1.0]
                .into_iter()
                .flat_map(|x| {
                    let y = if x == 0.0 { [0.0, 0.3, 0.7, 1.0] } else { ys };
                    y.map(move |v| [x, v, 0.0])
                })
                .collect();
            let s = bspline(1, 3, &[0.0, 0.0, 1.0, 1.0], &BEZ3, &points);
            let part = make_nurb(&k, &s).unwrap().unwrap();
            let net = part.control_point_net().unwrap();
            assert!(grid_has_non_monotonic_points_to_rounding(
                &net.points,
                net.v_count,
                false,
                false
            )
            .unwrap());
            assert_eq!(certify_monotone_net(&part, &net).unwrap(), valid);
        }
    }

    #[test]
    fn b_spline_net_doubles_back() {
        let mut pts = bicubic_points();
        pts[2 * 4 + 1] = [0.2, 1.0, 0.0];
        pts[2 * 4 + 2] = [0.2, 2.0, 0.0];
        let s = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        expect(
            &s,
            2,
            &[(
                B_SPLINE_SURFACE_TYPE,
                5,
                "Bad NonMonotonic CPts",
                "SmBSplineSurface Control Net doubles back on itself probably making a self intersecting surface",
            )],
        );
    }

    /// The sphere of tangency-labs/solidcore#2560: radius 2.5 centred `(0, 0, 5) + t`,
    /// its net the net of the sphere at `(0, 0, 5)` moved through its homogeneous control
    /// points (`[x w + w t, w]`, as a rigid move of a record does). Dividing by `w` again
    /// rounds differently for `w = 1` and `w = sqrt(2) / 2`, so the Euclidean points of
    /// each collapsed pole row alternate by one ulp of the coordinate.
    fn sphere_moved_homogeneously(k: &Kernel, t: [f64; 3]) -> Surface {
        let build = |origin: Point3| {
            let d = Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0);
            let opts = SphereOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            };
            let s = Surface::from(Sphere::new(k, origin, X, Y, d, 2.5, opts).unwrap());
            s.kind_with_nurb(k).unwrap();
            s
        };
        let at_origin = build(Point3::new(0.0, 0.0, 5.0));
        let (nu, nv, cps) = b_spline_part(&at_origin).unwrap().control_points().unwrap();
        // the analytic sphere is built at the moved centre, so only the net carries the noise
        let mut moved = build(Point3::new(t[0], t[1], 5.0 + t[2]));
        let SurfaceKind::Sphere(sp) = moved.kind_mut() else {
            unreachable!("built as a sphere")
        };
        let b = sp.base_mut().base_mut();
        for i in 0..nu {
            for j in 0..nv {
                let p = cps[i * nv + j];
                let w = if p.w == NOW { 1.0 } else { p.w };
                let q = Point3::new(p.x + w * t[0], p.y + w * t[1], p.z + w * t[2]);
                b.set_control_point(ControlPointForm::HomogeneousRational, i, j, q, w)
                    .unwrap();
            }
        }
        moved
    }

    /// tangency-labs/solidcore#2560: a sphere's net has a collapsed row of control points
    /// at each pole, and consecutive points of a collapsed row are exactly equal, so test
    /// #5 passes over their zero-length steps. One ulp of noise along such a row is a
    /// zigzag whose steps reverse at every point. Past about 8192 mm from the origin one
    /// ulp is above `EFF_ZERO`, which is where upstream's absolute zero stops recognising
    /// such a step and the check reads a 180-degree turn at every point of the pole
    /// column. The step is noise: the row is collapsed to within one ulp, 1/2,750,000 of
    /// `SM_ZONE_TOL_3D`.
    #[test]
    fn issue_2560_one_ulp_noise_along_a_pole_row_is_not_a_reversal() {
        const T: [f64; 3] = [1.0e5, -7.0e4, 3.0e4];
        let k = Kernel::default();

        let moved = sphere_moved_homogeneously(&k, T);
        assert_eq!(
            failed_tests(&k, &moved),
            (true, vec![]),
            "the moved sphere's net is the sphere to rounding"
        );

        // at the origin the pole rows stay bit-identical, so the row has no steps at all
        let near = sphere_moved_homogeneously(&k, [0.0, 0.0, 0.0]);
        assert_eq!(failed_tests(&k, &near), (true, vec![]));
    }

    /// A net that really doubles back is still refused: its steps are far longer than the
    /// rounding of their own endpoints, so none of them is passed over
    /// (#2560; the planar G2 Setback patches of
    /// finding `blend.blend_corner--planar-g2-setback-patch-net-doubles-back`
    /// turn back between steps of 3.3e-2 and 5.3e-1).
    #[test]
    fn issue_2560_a_real_reversal_is_still_refused() {
        let mut pts = bicubic_points();
        pts[2 * 4 + 1] = [0.2, 1.0, 0.0];
        pts[2 * 4 + 2] = [0.2, 2.0, 0.0];
        let s = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        let k = Kernel::default();
        let (ok, failed) = failed_tests(&k, &s);
        assert!(!ok);
        assert_eq!(failed, vec![(B_SPLINE_SURFACE_TYPE, 5)], "{failed:?}");
    }

    /// [`fails_net_fold_test`] answers test #5 alone as the whole check runs it: the net that
    /// doubles back fails it, and the same net without the reversal passes it, as it passes the
    /// whole check.
    #[test]
    fn the_fold_test_agrees_with_test_5() {
        let k = Kernel::default();
        let plain = bspline(3, 3, &BEZ3, &BEZ3, &bicubic_points());
        assert_eq!(failed_tests(&k, &plain), (true, vec![]));
        assert!(!fails_net_fold_test(&k, &plain).unwrap());
        let mut pts = bicubic_points();
        pts[2 * 4 + 1] = [0.2, 1.0, 0.0];
        pts[2 * 4 + 2] = [0.2, 2.0, 0.0];
        let folded = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        assert!(fails_net_fold_test(&k, &folded).unwrap());
    }

    /// tangency-labs/solidcraft#36482: a steep bump over a flat square turns the control lines
    /// through it by 180 - 2 atan(1 / 20) = 174.3 degrees at its top, more than test #5's 170.
    /// The control points are over (i, j), so x = 3u and y = 3v: the surface is the graph of a
    /// height over the plane and nowhere folds. With the point also moved back past its
    /// neighbour (x from 1 to -1, the step from x = 0 then pointing backwards) it is no longer
    /// proved so, and fails as before.
    #[test]
    fn issue_36482_a_steep_bump_over_a_plane_is_not_a_fold() {
        let k = Kernel::default();
        let mut pts = Vec::new();
        for i in 0..4 {
            for j in 0..4 {
                pts.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        pts[4 + 1] = [1.0, 1.0, 20.0];
        let bump = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        assert_eq!(failed_tests(&k, &bump), (true, vec![]));
        assert!(!fails_net_fold_test(&k, &bump).unwrap());
        pts[4 + 1] = [-1.0, 1.0, 20.0];
        let folded = bspline(3, 3, &BEZ3, &BEZ3, &pts);
        assert!(fails_net_fold_test(&k, &folded).unwrap());
    }

    /// tangency-labs/solidcraft#36482: Boundary Surface stores its crowned sheets as rational,
    /// with weights that are 1 up to rounding. The bump of
    /// `issue_36482_a_steep_bump_over_a_plane_is_not_a_fold`, moved 10000 mm from the origin,
    /// with weights 1 - 2^-52, 1 and 1 + 2^-52: `D` = 2^-52 and the net's box has diagonal
    /// sqrt(9 + 9 + 400) = 20.4, so a step is moved by 2 D R = 9e-15 at most against its
    /// length of 1 mm: still proved to lie over the plane. With the raised point's weight 2,
    /// `D` = 1/3 and 2 D R = 13.6 mm, more than the step: not decided here.
    #[test]
    fn issue_36482_weights_equal_up_to_rounding_are_proved_over_the_plane() {
        let k = Kernel::default();
        let surface = |weight: &dyn Fn(usize) -> f64| {
            let net = (0..4_u32)
                .map(|i| {
                    (0..4_u32)
                        .map(|j| {
                            let w = weight((4 * i + j) as usize);
                            let z = if (i, j) == (1, 1) { 20.0 } else { 0.0 };
                            let (x, y) = (10_000.0 + f64::from(i), -10_000.0 + f64::from(j));
                            CPoint::new(x * w, y * w, z * w, w)
                        })
                        .collect()
                })
                .collect();
            let nurb = NlSurface::new(net, 3, 3, BEZ3.to_vec(), BEZ3.to_vec()).unwrap();
            Surface::from(BSplineSurface::from_nurb(nurb, false))
        };
        let proved = |s: &Surface| {
            let part = make_nurb(&k, s).unwrap().unwrap();
            certify_over_plane(&part, &part.control_point_net().unwrap()).unwrap()
        };
        let rounded = surface(&|n| [1.0 - f64::EPSILON, 1.0, 1.0 + f64::EPSILON][n % 3]);
        assert!(proved(&rounded));
        assert!(!fails_net_fold_test(&k, &rounded).unwrap());
        assert!(!proved(&surface(&|n| if n == 5 { 2.0 } else { 1.0 })));
    }

    /// tangency-labs/solidcraft#32234: the closed shell of a rounded block has a corner patch
    /// whose pole, one point 7681 mm from the origin, was control points 2^-37 (7.3e-12) to
    /// either side of it in turn: steps of 1.5e-11, where the rounding of two such points is
    /// 8.5e-12, so each step looked like the net turning back. The end line lies within the
    /// tolerance tests #2 and #3 take a line for collapsed at, so it is a pole and has no
    /// direction. Here a flat fan of four lines out of that point, its pole each of the four
    /// end lines in turn. A pole 2e-8 mm across still counts as one for the fold test, though
    /// such a side, a point only nearly, fails `SmSurface` test #5. An end line that zigzags
    /// over 2e-2 mm is no pole, nor does a pole hide the line beside it doubling back.
    #[test]
    fn issue_32234_a_noisy_pole_line_is_not_a_reversal() {
        // `noise`: how far the pole's points are apart along x; `beside`: the y of the four
        // points of the line beside the pole
        let fan = |noise: f64, beside: [f64; 4]| -> Vec<[f64; 3]> {
            let zigzag = [0.0, -noise, noise, -noise];
            let mut pts = Vec::new();
            for (i, spread) in [-1.5, -0.5, 0.5, 1.5].into_iter().enumerate() {
                pts.push([3000.0 + zigzag[i], 5000.0, 5000.0]);
                pts.push([3100.0, 5000.0 + beside[i], 5000.0]);
                pts.push([3200.0, 5000.0 + 100.0 * spread, 5000.0]);
                pts.push([3300.0, 5000.0 + 150.0 * spread, 5000.0]);
            }
            pts
        };
        // the four nets with the pole as first column, last column, first row and last row
        let turned = |pts: &[[f64; 3]]| -> [Vec<[f64; 3]>; 4] {
            let of = |at: fn(usize, usize) -> usize| -> Vec<[f64; 3]> {
                (0..16).map(|l| pts[at(l / 4, l % 4)]).collect()
            };
            [
                of(|i, j| 4 * i + j),
                of(|i, j| 4 * i + 3 - j),
                of(|i, j| 4 * j + i),
                of(|i, j| 4 * j + 3 - i),
            ]
        };
        let k = Kernel::default();
        let even = [-75.0, -25.0, 25.0, 75.0];
        let two_to_minus_37 = 1.0 / 137_438_953_472.0;
        let folded = vec![(B_SPLINE_SURFACE_TYPE, 5)];
        let nearly_a_point = vec![(SURFACE_TYPE, 5)];
        for (what, noise, beside, failed) in [
            ("an exact pole", 0.0, even, vec![]),
            ("the issue's pole", two_to_minus_37, even, vec![]),
            ("a pole 2e-8 across", 1.0e-8, even, nearly_a_point),
            ("an end line 2e-2 long", 1.0e-2, even, folded.clone()),
            (
                "a line beside the pole that doubles back",
                two_to_minus_37,
                [-75.0, 200.0, -200.0, 75.0],
                folded.clone(),
            ),
        ] {
            for (side, pts) in turned(&fan(noise, beside)).iter().enumerate() {
                let s = bspline(3, 3, &BEZ3, &BEZ3, pts);
                assert_eq!(
                    failed_tests(&k, &s),
                    (failed.is_empty(), failed.clone()),
                    "{what}, side {side}"
                );
                assert_eq!(
                    fails_net_fold_test(&k, &s).unwrap(),
                    failed == folded,
                    "{what}, side {side}: the fold test alone"
                );
            }
        }
    }

    /// An end line of close control points is a pole only where its weights are positive: with
    /// the weights 1, -1/2, -1/2, 1 the denominator of the line has a zero, so the four points,
    /// 7.3e-12 to either side of one another, carry a curve that runs to infinity. The fold test
    /// reads the steps of such a line, as it did before poles were passed over; with weights
    /// that are positive the line is a pole.
    #[test]
    fn issue_32234_a_close_end_line_with_a_weight_not_positive_is_no_pole() {
        let k = Kernel::default();
        let step = 1.0 / 137_438_953_472.0;
        // the pole is the first row, 3000 mm out; the rows after it fan out
        let mut points = Vec::new();
        for x in [0.0, 100.0, 200.0, 300.0] {
            for (j, spread) in [-1.5, -0.5, 0.5, 1.5].into_iter().enumerate() {
                let noise = [0.0, -step, step, -step][j];
                points.push(Point3::new(
                    3000.0 + if x == 0.0 { noise } else { x },
                    5000.0 + 0.5 * x * spread,
                    5000.0,
                ));
            }
        }
        // powers of two, so the homogeneous points hold the noise exactly
        for (first_row, pole) in [
            ([1.0, 0.5, 0.5, 1.0], true),
            ([1.0, -0.5, -0.5, 1.0], false),
            ([1.0, 1.0, -0.5, 1.0], false),
        ] {
            let weight = |l: usize| first_row.get(l).copied().unwrap_or(1.0);
            let rows = (0..4)
                .map(|i| {
                    (0..4)
                        .map(|j| CPoint::weighted(points[4 * i + j], weight(4 * i + j)))
                        .collect()
                })
                .collect();
            let nurb = NlSurface::new(rows, 3, 3, BEZ3.to_vec(), BEZ3.to_vec()).unwrap();
            let s = Surface::from(BSplineSurface::from_nurb(nurb, false));
            assert_eq!(
                fails_net_fold_test(&k, &s).unwrap(),
                !pole,
                "weights {first_row:?}"
            );
        }
        // the net itself, for weights that leave no Euclidean point to read back
        for (w, pole) in [
            (0.5, true),
            (0.0, false),
            (-0.5, false),
            (f64::NAN, false),
            (f64::INFINITY, false),
        ] {
            let mut weights = vec![1.0; points.len()];
            weights[1] = w;
            let net = ControlPointNet {
                u_count: 4,
                v_count: 4,
                points: points.clone(),
                weights,
            };
            let poles = Poles::of(&net, ZONE_TOL_3D / 10.0).unwrap();
            assert_eq!(poles.rows, [pole, false], "weight {w}");
            assert_eq!(poles.cols, [false, false], "weight {w}");
        }
    }

    /// A grid whose one line walks `back` along x while its neighbour walks `straight`,
    /// laid out twice: down a column (row size 2, so no row holds two steps to compare)
    /// and along a row (two rows of four, so no column holds two). Only the pass along
    /// `back` can report a turn.
    fn one_line_grids(
        back: [f64; 4],
        straight: [f64; 4],
    ) -> [(&'static str, Vec<Point3>, usize); 2] {
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let col: Vec<Point3> = back
            .iter()
            .zip(straight.iter())
            .flat_map(|(&b, &s)| [p(b, 0.0), p(s, 1.0)])
            .collect();
        let row: Vec<Point3> = back
            .iter()
            .map(|&x| p(x, 0.0))
            .chain(straight.iter().map(|&x| p(x, 1.0)))
            .collect();
        [("column", col, 2), ("row", row, 4)]
    }

    /// A step within rounding carries no direction, so it may not become the step the
    /// next one is compared against: upstream replaces the last difference with the
    /// skipped one, which lets the step after it be skipped too and hides a reversal
    /// across the short step. Along `0, 1, 1 + one ulp, 0` the 180-degree turn is real
    /// and has to be refused, although upstream passes over it; a separator of 5e-7, far
    /// above the rounding of a coordinate of 1, is not passed over by either (#2560).
    #[test]
    fn issue_2560_a_reversal_after_a_step_of_rounding_is_refused() {
        // a plain monotonic neighbour, so only the doubling-back pass can fail
        const STRAIGHT: [f64; 4] = [0.0, 1.0, 2.0, 3.0];
        // a real reversal whose two long steps are separated by a short one
        let ulp: [f64; 4] = [0.0, 1.0, 1.0 + f64::EPSILON, 0.0];
        let micron: [f64; 4] = [0.0, 1.0, 1.0 + 5.0e-7, 0.0];

        for (separator, back, upstream_sees_it) in [("one ulp", ulp, false), ("5e-7", micron, true)]
        {
            for (what, points, row_size) in one_line_grids(back, STRAIGHT) {
                assert_eq!(
                    grid_has_non_monotonic_points(&points, row_size, false, false).unwrap(),
                    upstream_sees_it,
                    "{what}, separator {separator}: upstream carries a skipped step forward"
                );
                assert!(
                    grid_has_non_monotonic_points_to_rounding(&points, row_size, false, false)
                        .unwrap(),
                    "{what}, separator {separator}: a step of rounding may not replace the \
                     last step that had a direction"
                );
            }
        }
    }

    /// The bound is the rounding of the two points a step is between, so a reversal of
    /// real length is reported however short it is: 1e-7 mm, a tenth of the distance the
    /// check's own tests #2 and #3 take two points for coincident at, is refused both at
    /// the origin and at 1e5 mm from it, where one ulp of a coordinate is 1.5e-11 and the
    /// bound is 1.1e-10 (#2560; a bound fixed at `SM_ZONE_TOL_3D / 10` would accept it).
    #[test]
    fn issue_2560_a_reversal_of_a_tenth_of_a_micron_is_refused() {
        const STEP: f64 = 1.0e-7;

        for base in [0.0, 1.0e5] {
            let back = [base, base + STEP, base, base + STEP];
            let straight = [base, base + 1.0, base + 2.0, base + 3.0];
            for (what, points, row_size) in one_line_grids(back, straight) {
                assert!(
                    grid_has_non_monotonic_points_to_rounding(&points, row_size, false, false)
                        .unwrap(),
                    "{what} at {base}: a 1e-7 mm reversal is a reversal"
                );
            }
        }
    }

    /// A closed row's closing step — its last point back to its first — is the difference
    /// the walk starts with. Far from the origin that step can be pure rounding and still
    /// be longer than an absolute `SM_EFF_ZERO`, and then the seam of a plain triangle is
    /// reported: its three real steps turn by 90 and 45 degrees, and only the 1e-11
    /// closing step looks like a reversal against the first. The bound at these
    /// coordinates is 1.1e-10, so that step carries no direction and the seam is clean
    /// (#2560; the same fix as at a pole, in a closed row).
    #[test]
    fn issue_2560_a_closed_seam_step_of_rounding_is_not_a_reversal() {
        const B: f64 = 1.0e5;
        // above EFF_ZERO (1e-12), inside the bound at these coordinates (1.1e-10)
        const NOISE: f64 = 1.0e-11;

        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        // row 0 is the triangle, its closing step NOISE long; row 1 is a clean square, so
        // only the first row's seam can be reported (the columns hold one step each)
        let points = vec![
            p(B, 0.0),
            p(B - 1.0, 0.0),
            p(B - 1.0, 1.0),
            p(B - NOISE, 1.0e-13),
            p(B, 10.0),
            p(B + 1.0, 10.0),
            p(B + 1.0, 11.0),
            p(B, 11.0),
        ];

        // the grid's closed row is upstream's bClosedCol, the fourth argument
        assert!(
            grid_has_non_monotonic_points(&points, 4, false, true).unwrap(),
            "upstream reads a direction off the rounding-sized closing step"
        );
        assert!(
            !grid_has_non_monotonic_points_to_rounding(&points, 4, false, true).unwrap(),
            "the closing step is within the rounding of its own two points"
        );
    }

    /// A closed line whose last point misses its first by less than the tolerance it was found
    /// closed within: the gap points anywhere, and is not a step. A gap past that tolerance is
    /// one, and a line that turns back across the seam still does, gap or not.
    #[test]
    fn a_closed_lines_gap_within_its_closure_tolerance_is_not_a_reversal() {
        const TOL: f64 = 1.0e-6;
        let folds = |line: &[Point3], seam_gap: f64| {
            let up = Vec3::new(0.0, 0.0, 10.0);
            let points: Vec<_> = line
                .iter()
                .copied()
                .chain(line.iter().map(|&p| p + up))
                .collect();
            grid_non_monotonic(
                &points,
                line.len(),
                false,
                true,
                Zero::Rounding,
                Poles::default(),
                seam_gap,
            )
            .unwrap()
        };
        let p = |x, y| Point3::new(x, y, 0.0);
        // a square ring from the middle of a side, travelling up, ending `gap` past its start
        let ring = |gap: f64| {
            [
                p(1.0, 0.0),
                p(1.0, 1.0),
                p(-1.0, 1.0),
                p(-1.0, -1.0),
                p(1.0, -1.0),
                p(1.0, gap),
            ]
        };
        for gap in [1.0e-11, 1.0e-9, 0.9 * TOL] {
            assert!(
                folds(&ring(gap), 0.0),
                "{gap}: read as a step, it turns back"
            );
            assert!(!folds(&ring(gap), TOL), "{gap}: within the closure");
            assert!(!folds(&ring(-gap), TOL), "{gap}: short of the start");
        }
        assert!(
            folds(&ring(2.0 * TOL), TOL),
            "a step past the closure is a step"
        );
        // (0, 0) to (2, 0) and back to a gap from the start, which it leaves along +x again
        for gap in [0.0, 1.0e-9] {
            let line = [
                p(0.0, 0.0),
                p(2.0, 0.0),
                p(2.0, 1.0),
                p(3.0, 0.0),
                p(gap, 0.0),
            ];
            assert!(
                folds(&line, TOL),
                "{gap}: the steps beside the seam turn back"
            );
        }
        // a corner of 174 degrees at the seam, with the gap square to it: a turn of 87 degrees
        // to the gap and one of 87 from it, which reading the gap as a step passes
        let (sin, cos) = (det::sin(3f64.to_radians()), det::cos(3f64.to_radians()));
        let corner = |gap: f64| {
            [
                p(0.0, 0.0),
                p(cos, sin),
                p(3.0, -1.0),
                p(2.0, -2.0),
                p(cos, -sin - gap),
                p(0.0, -gap),
            ]
        };
        assert!(folds(&corner(0.0), TOL), "no gap: a turn of 174 degrees");
        assert!(!folds(&corner(1.0e-9), 0.0), "the gap read as a step");
        assert!(
            !folds(&corner(1.0e-9), TOL),
            "a gap passed over refuses nothing the gap as a step passes"
        );
    }

    /// A pole and the gap of a closed line are read apart: a net of rings that end a rounding
    /// error from their start, closing on a noisy point, passes only with both, and a ring that
    /// turns back is refused with both. The rings run along rows, then along columns.
    #[test]
    fn a_noisy_pole_and_a_closed_lines_gap_are_each_passed_over_on_their_own() {
        const TOL: f64 = 1.0e-6;
        const NOISE: f64 = 1.0e-9;
        let p = Point3::new;
        // the pole's points alternate along x; each ring is a square from the middle of a side
        let pole = [0.0, NOISE, 0.0, NOISE, 0.0, NOISE].map(|x| p(x, 0.0, 0.0));
        let ring = |r: f64| {
            [
                p(r, 0.0, r),
                p(r, r, r),
                p(-r, r, r),
                p(-r, -r, r),
                p(r, -r, r),
                p(r, NOISE, r),
            ]
        };
        let mut back = ring(2.0);
        back[2] = p(2.0, 1.0, 2.0);
        for (last, turns) in [(ring(2.0), false), (back, true)] {
            let lines = [pole, ring(1.0), last];
            let rows: Vec<_> = lines.iter().flatten().copied().collect();
            let cols: Vec<_> = (0..6).flat_map(|j| lines.map(|line| line[j])).collect();
            for (what, points, u_count, v_count) in [("rows", rows, 3, 6), ("columns", cols, 6, 3)]
            {
                let net = ControlPointNet {
                    u_count,
                    v_count,
                    points,
                    weights: Vec::new(),
                };
                let poles = Poles::of(&net, TOL).unwrap();
                let along_rows = what == "rows";
                assert_eq!(poles.rows, [along_rows, false], "{what}");
                assert_eq!(poles.cols, [!along_rows, false], "{what}");
                let folds = |poles, seam_gap| {
                    let (zero, points) = (Zero::Rounding, &net.points);
                    grid_non_monotonic(
                        points,
                        v_count,
                        !along_rows,
                        along_rows,
                        zero,
                        poles,
                        seam_gap,
                    )
                    .unwrap()
                };
                assert!(folds(Poles::default(), 0.0), "{what}: neither");
                assert!(folds(poles, 0.0), "{what}: the gap read as a step");
                assert!(folds(Poles::default(), TOL), "{what}: the pole read");
                assert_eq!(folds(poles, TOL), turns, "{what}: both passed over");
            }
        }
    }

    /// Put the same closed line along rows and columns. The other direction has only
    /// one step, so it cannot account for either result.
    fn expect_closed_grid_line(line: &[Point3], absolute: bool, rounding: bool) {
        for closed_col in [false, true] {
            let lifted = |p: Point3| p + Vec3::new(0.0, 0.0, 10.0);
            let points: Vec<_> = if closed_col {
                line.iter().flat_map(|&p| [p, lifted(p)]).collect()
            } else {
                line.iter()
                    .copied()
                    .chain(line.iter().copied().map(lifted))
                    .collect()
            };
            let row_size = if closed_col { 2 } else { line.len() };
            assert_eq!(
                grid_has_non_monotonic_points(&points, row_size, closed_col, !closed_col).unwrap(),
                absolute,
                "absolute criterion, closed_col={closed_col}, line={line:?}"
            );
            assert_eq!(
                grid_has_non_monotonic_points_to_rounding(
                    &points,
                    row_size,
                    closed_col,
                    !closed_col
                )
                .unwrap(),
                rounding,
                "rounding criterion, closed_col={closed_col}, line={line:?}"
            );
        }
    }

    /// The only reversal is at (2, 0): the incoming step (1, 0) turns 180 degrees
    /// against the closing step (-2, 0). Every other turn is at most 135 degrees.
    #[test]
    fn issue_2683_closed_seam_reversal_is_found_from_every_start() {
        for base in [0.0, 1.0e5] {
            let p = |x, y| Point3::new(base + x, y, 0.0);
            let line = [p(0.0, 0.0), p(0.0, 1.0), p(1.0, 0.0), p(2.0, 0.0)];
            for reverse in [false, true] {
                let mut line = line.to_vec();
                if reverse {
                    line.reverse();
                }
                for _ in 0..line.len() {
                    expect_closed_grid_line(&line, true, true);
                    line.rotate_left(1);
                }
            }
        }
    }

    /// A repeated seam carries no direction. The rounding walk must compare the
    /// first and last real steps across it, even with repeated points at both ends.
    #[test]
    fn issue_2683_closed_seam_reversal_across_coincident_points_is_found() {
        let p = |x, y| Point3::new(x, y, 0.0);
        let coincident = vec![
            p(0.0, 0.0),
            p(0.0, 0.0),
            p(-1.0, 0.0),
            p(-1.0, 1.0),
            p(-2.0, 0.0),
            p(0.0, 0.0),
            p(0.0, 0.0),
        ];
        let rounding = vec![
            p(1.0e5, 0.0),
            p(1.0e5 + 1.0e-11, 0.0),
            p(1.0e5 - 1.0, 0.0),
            p(1.0e5 - 1.0, 1.0),
            p(1.0e5 - 2.0, 0.0),
            p(1.0e5 - 1.0e-11, 0.0),
            p(1.0e5, 0.0),
        ];
        for (line, absolute) in [(coincident, false), (rounding, true)] {
            for reverse in [false, true] {
                let mut line = line.clone();
                if reverse {
                    line.reverse();
                }
                for _ in 0..line.len() {
                    // The absolute criterion still skips pairs adjacent to a zero step.
                    expect_closed_grid_line(&line, absolute, true);
                    line.rotate_left(1);
                }
            }
        }
    }

    #[test]
    fn issue_2683_open_line_does_not_gain_a_closing_step() {
        let line = [O, Y, X, X * 2.0];
        let lifted = |p: Point3| p + Vec3::new(0.0, 0.0, 10.0);
        let rows: Vec<_> = line
            .into_iter()
            .chain(line.into_iter().map(lifted))
            .collect();
        let cols: Vec<_> = line.into_iter().flat_map(|p| [p, lifted(p)]).collect();
        for (points, row_size) in [(rows, 4), (cols, 2)] {
            assert!(!grid_has_non_monotonic_points(&points, row_size, false, false).unwrap());
            assert!(
                !grid_has_non_monotonic_points_to_rounding(&points, row_size, false, false)
                    .unwrap()
            );
        }
    }

    /// Completing the cycle must still accept a square, an entirely collapsed line
    /// and #2560's triangle whose closing step is only coordinate rounding.
    #[test]
    fn issue_2683_closed_lines_without_a_real_reversal_are_accepted() {
        let p = |x, y| Point3::new(x, y, 0.0);
        let square = vec![p(0.0, 0.0), p(0.0, 1.0), p(1.0, 1.0), p(1.0, 0.0)];
        let collapsed = vec![p(1.0e5, 0.0); 4];
        let noisy_seam = vec![
            p(1.0e5, 0.0),
            p(1.0e5 - 1.0, 0.0),
            p(1.0e5 - 1.0, 1.0),
            p(1.0e5 - 1.0e-11, 1.0e-13),
        ];
        for (mut line, absolute) in [(square, false), (collapsed, false), (noisy_seam, true)] {
            for _ in 0..line.len() {
                expect_closed_grid_line(&line, absolute, false);
                line.rotate_left(1);
            }
        }
    }

    #[test]
    fn small_square_planes_are_checked_for_point_size_in_model_units() {
        let k = Kernel::default();
        let square = |side| {
            let domain = Extent2d::from_bounds(0.0, 0.0, side, side);
            Surface::from(Plane::new(O, X, Y, Vec2::new(1.0, 1.0), &domain))
        };
        // The taper in #32257 leaves a square wider than the surface's positional tolerance.
        let (valid, failed) = failed_tests(&k, &square(0.00005));
        assert!(valid, "a square 0.00005 mm across failed {failed:?}");
        // A patch whose entire control net fits within the point tolerance still fails test 2.
        let (_, failed) = failed_tests(&k, &square(0.0000005));
        assert!(failed.contains(&(SURFACE_TYPE, 2)), "{failed:?}");
    }

    #[test]
    fn plane_negative_scale() {
        let want = [(PLANE_TYPE, 3, "Scale", "m_vUVScale should be positive in X")];
        expect(&plane(-1.0), 2, &want);
        expect(&with_nurb(plane(-1.0)), 2, &want);
    }

    #[test]
    fn cone_negative_radius_puts_apex_inside() {
        let radius = (
            CONE_TYPE,
            0,
            "Bad Cone Radius",
            "TopRadius or BotRadius is negative. Both must be >= 0.0 to ensure the apex is not within the domain)",
        );
        let pole = (
            CONE_TYPE,
            6,
            "Bad Cone Pole",
            "Cone apex (where radius == 0.0) is within the Cone's AnalIvlV placing a pole on the surface interior.",
        );
        expect(&cone(-1.0), 2, &[radius, pole]);
        // SM_LEVEL_GIVEN skips the base classes' checks
        expect(&cone(-1.0), LEVEL_GIVEN, &[radius, pole]);
        // with the NURB form, the net through the apex also folds back
        let fold = (
            B_SPLINE_SURFACE_TYPE,
            5,
            "Bad NonMonotonic CPts",
            "SmBSplineSurface Control Net doubles back on itself probably making a self intersecting surface",
        );
        expect(&with_nurb(cone(-1.0)), 2, &[fold, radius, pole]);
    }

    /// The 200 rigid motions of #3386 with translations of up to `reach` per axis (the
    /// issue's generator, whose reach is 1000), each as the placement and per-axis scale
    /// `topology::brep::mirror::transform_matrix` hands a surface for the issue's
    /// row-vector matrix (a rotation about a random axis, then the translation).
    fn issue_3386_motions(reach: f64) -> Vec<(Axis2Placement, Vec3)> {
        let mut x: u64 = 12345;
        let mut rnd = || {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((x >> 11) as f64) / ((1u64 << 53) as f64)
        };
        (0..200)
            .map(|_| {
                let v = [rnd() - 0.5, rnd() - 0.5, rnd() - 0.5];
                let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                let d = v.map(|c| c / len);
                let (s, c) = det::sin_cos(rnd() * 6.0);
                let t = Vec3::new(rnd() * reach, rnd() * reach, rnd() * reach);
                let k = 1.0 - c;
                // the matrix's rows: the images of the x, y and z axes
                let row0 = Vec3::new(
                    c + d[0] * d[0] * k,
                    d[1] * d[0] * k + d[2] * s,
                    d[2] * d[0] * k - d[1] * s,
                );
                let row1 = Vec3::new(
                    d[0] * d[1] * k - d[2] * s,
                    c + d[1] * d[1] * k,
                    d[2] * d[1] * k + d[0] * s,
                );
                let row2 = Vec3::new(
                    d[0] * d[2] * k + d[1] * s,
                    d[1] * d[2] * k - d[0] * s,
                    c + d[2] * d[2] * k,
                );
                let place = Axis2Placement::new(t, row0 / row0.length(), row1 / row1.length());
                let scale = Vec3::new(row0.length(), row1.length(), row2.length());
                (place, scale)
            })
            .collect()
    }

    /// A pointed cone (base radius 5, apex at height 10) is valid after every rigid motion
    /// of #3386, and after the same motions moved 10, 100 and 1000 times as far. Two
    /// roundings grew with the distance moved: the generator's speed, which
    /// `Line::transform` takes as the difference of two moved points and the cone's
    /// transform kept, drifted from the 1/cos of the half angle that
    /// `Bad Cone Line Scale` checks (1.8e-11 at 1e5), and the apex parameter, from
    /// inverting the moved apex point on the moved line, fell inside the height domain
    /// that `Bad Cone Pole` checks (1.09e-12 inside at motion 14).
    #[test]
    fn a_rigid_motion_keeps_a_pointed_cone_apex_on_its_end() {
        let k = Kernel::default();
        for reach in [1.0e3, 1.0e4, 1.0e5, 1.0e6] {
            let mut bad = Vec::new();
            for (i, (place, scale)) in issue_3386_motions(reach).iter().enumerate() {
                let mut cone =
                    crate::primitive::api_primitives::create_cone_surface(&k, O, 5.0, 0.0, 10.0)
                        .unwrap();
                cone.transform(&k, place, Some(*scale)).unwrap();
                let (ok, failed) = failures(&Surface::from(cone), 2);
                if !ok {
                    bad.push((i, failed));
                }
            }
            assert!(
                bad.is_empty(),
                "reach {reach}: {} bad, first {:?}",
                bad.len(),
                bad.first()
            );
        }
    }

    /// A ring of radial width 2.65 a hair off flat (heights 1.3e-5 and 2.1e-5, a revolved
    /// line a few 1e-4 degrees off perpendicular to the axis) is a cone of half angle about
    /// 89.9997 degrees. Its generator scale, length/height, is right; only 1/cos of the
    /// half angle in degrees is rounded, by more than a relative `EFF_ZERO` of a scale of 2e5.
    #[test]
    fn nearly_flat_cone_passes_the_generator_scale_check() {
        for height in [1.3e-5, 2.1e-5] {
            let s = Surface::from(Cone::new_bounded(
                O,
                X,
                Y,
                1.0,
                1.0 + 2.65,
                0.0,
                360.0,
                height,
                false,
                false,
                false,
            ));
            assert_clean(&s);
        }
    }

    /// Radial width 2.65e10 over height 1e-6: the line scale is 2.65e16 but the half angle rounds
    /// to 90 degrees (1/cos 1.6e16), so the angle cannot represent the cone and test 5 refuses.
    #[test]
    fn cone_whose_angle_rounds_to_flat_is_refused() {
        let s = Surface::from(Cone::new_bounded(
            O,
            X,
            Y,
            1.0,
            1.0 + 2.65e10,
            0.0,
            360.0,
            1e-6,
            false,
            false,
            false,
        ));
        let (ok, failed) = failures(&s, 0);
        assert!(
            !ok && failed.iter().any(|f| (f.0, f.1) == (CONE_TYPE, 5)),
            "{failed:?}"
        );
    }

    /// Radial width 1000 over height 1000 * tan(1e-6 degrees): a consistent cone at 89.999999
    /// degrees, where the propagated tolerance is about 1e-7 of the scale, not a refusal.
    #[test]
    fn consistent_cone_at_89_999999_degrees_is_accepted() {
        let height = 1000.0 * det::tan((1e-6_f64).to_radians());
        let s = Surface::from(Cone::new_bounded(
            O,
            X,
            Y,
            1.0,
            1.0 + 1000.0,
            0.0,
            360.0,
            height,
            false,
            false,
            false,
        ));
        assert_clean(&s);
    }

    #[test]
    fn generator_scale_tolerance_still_refuses_a_wrong_scale() {
        let half_angle = det::atan2(2.65_f64, 1.3e-5);
        let scale = 1.0 / det::cos(half_angle);
        let tol = generator_scale_tolerance(scale, half_angle);
        // the rounding of the angle is covered ...
        assert!(tol > 1e-6 && tol < 1e-4, "{tol}");
        // ... a scale off by 1e-6 of itself, or by 1e-9 on a gentle cone, is not
        assert!(scale * 1e-6 > tol);
        let gentle = 0.3_f64;
        let tol = generator_scale_tolerance(1.0 / det::cos(gentle), gentle);
        assert!(1e-9 > tol, "{tol}");
    }

    #[test]
    fn revolution_of_a_tiny_generator() {
        let s = revolution([2.0, 0.0, 0.0], [2.0 + 1e-12, 0.0, 0.0]);
        expect(
            &s,
            2,
            &[(
                SURF_OF_REVOLUTION_TYPE,
                15,
                "Size",
                "Bad GenCurve length degenerates SurfOfRevolution to an approximate circular curve",
            )],
        );
    }

    /// Shifts every NURBS control point on `s` at `v = 0` (the start of the generator)
    /// along X by `dx` to simulate floating-point rounding or a real mismatch between
    /// the NURBS form and the generating curve.
    fn cylinder_with_nurb_start_shift(
        origin: Vec3,
        radius: f64,
        start_deg: f64,
        end_deg: f64,
        height: f64,
        dx: f64,
    ) -> Surface {
        let k = Kernel::default();
        let mut s = Surface::from(Cone::new_cylinder_bounded(
            origin, X, Y, radius, start_deg, end_deg, height, false, false, false,
        ));
        s.kind_with_nurb(&k).unwrap();
        let (nu, nv, cps) = b_spline_part(&s).unwrap().control_points().unwrap();
        let SurfaceKind::Cone(cone) = s.kind_mut() else {
            unreachable!("built as a cylinder")
        };
        let b = cone.base_mut();
        for i in 0..nu {
            let p = cps[i * nv];
            let w = if p.w == NOW { 1.0 } else { p.w };
            let q = Point3::new(p.x + w * dx, p.y, p.z);
            b.set_control_point(ControlPointForm::HomogeneousRational, i, 0, q, w)
                .unwrap();
        }
        s
    }

    #[test]
    fn issue_32211_long_cylinder_test_10_scales_with_generator_extent() {
        // A 60000-long radius-2 cylinder near the origin with ~3.5e-8 rounding in its
        // NURBS form at the near-origin end passes at every placement (origin, +100,
        // centered, and with v = 0.4567 crossing z = 0).
        for origin in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(100.0, 100.0, 100.0),
            Vec3::new(0.0, 0.0, -30_000.0),
            Vec3::new(0.0, 0.0, -27_402.0),
        ] {
            let s = cylinder_with_nurb_start_shift(origin, 2.0, 0.0, 90.0, 60_000.0, 3.5e-8);
            assert_clean(&s);
        }

        // A wide-radius, short cylinder whose start meridian passes through the origin
        // scales by its revolution radius as well as its generator length.
        let wide = cylinder_with_nurb_start_shift(
            Vec3::new(0.0, 60_000.0, 0.0),
            60_000.0,
            270.0,
            360.0,
            1.0,
            3.5e-8,
        );
        assert_clean(&wide);

        // Negative control 1: a real 1e-5 mismatch on the 60000-long cylinder is still
        // refused by test 10 (6.0001e-6 tolerance).
        let bad_long = cylinder_with_nurb_start_shift(O, 2.0, 0.0, 90.0, 60_000.0, 1e-5);
        let (ok, failed) = failures(&bad_long, 2);
        assert!(!ok);
        assert!(
            failed
                .iter()
                .any(|(t, idx, _, _)| *t == SURF_OF_REVOLUTION_TYPE && *idx == 10),
            "expected test 10 failure on 1e-5 defect, got {failed:?}"
        );

        // Negative control 2: a small 1-mm-long cylinder near the origin keeps its tight
        // tolerance and still refuses a 1e-8 defect.
        let bad_short = cylinder_with_nurb_start_shift(O, 2.0, 0.0, 90.0, 1.0, 1e-8);
        let (ok, failed) = failures(&bad_short, 2);
        assert!(!ok);
        assert!(
            failed
                .iter()
                .any(|(t, idx, _, _)| *t == SURF_OF_REVOLUTION_TYPE && *idx == 10),
            "expected test 10 failure on small cylinder 1e-8 defect, got {failed:?}"
        );
    }

    #[test]
    fn sphere_domain_past_the_pole() {
        let d = Extent2d::from_bounds(0.0, -100.0, 360.0, 80.0);
        let opts = SphereOptions {
            swap_uv: false,
            inside_out: false,
            circle_nurb: None,
        };
        let s = Surface::from(Sphere::new(&Kernel::default(), O, X, Y, d, 2.0, opts).unwrap());
        expect(
            &s,
            2,
            &[(
                SPHERE_TYPE,
                4,
                "Included Singularity",
                "Analytic V Direction Domain places v=-90 pole within domain interior",
            )],
        );
    }

    /// A surface of extrusion of the quadratic arc through (0, 0, 0), (1, 1, 0),
    /// (2, 0, 0) along `vec`, over the generator's interval by `v`, with the origin
    /// `origin` (the generator point at `0.3` when `None`).
    fn extrusion(vec: Vec3, v: (f64, f64), origin: Option<Point3>) -> Surface {
        let k = Kernel::default();
        let pts = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(2.0, 0.0, 0.0, NOW),
        ];
        let arc = NlCurve::new(pts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(arc, 3, false));
        let origin = origin.unwrap_or_else(|| gen.evaluate_point(&k, 0.3).unwrap());
        let d = Extent2d::from_bounds(0.0, v.0, 1.0, v.1);
        Surface::from(SurfOfExtrusion::new(&k, gen, origin, vec, d, false).unwrap())
    }

    #[test]
    fn valid_extrusion_passes_at_every_level() {
        let s = extrusion(Vec3::new(0.0, 0.0, 1.0), (0.0, 2.0), None);
        assert_clean(&s);
        assert_clean(&with_nurb(s));
    }

    /// A quarter circle of radius `r` about `center`, from 20 degrees past an axis that lies
    /// along none of the coordinates', swept 2 along its normal.
    fn corner_round(center: Point3, r: f64) -> Surface {
        let k = Kernel::default();
        let x = Vec3::new(0.36, 0.48, 0.8);
        let y = Vec3::new(-0.8, 0.6, 0.0);
        let turn = Extent1d::from_min_max(20.0, 110.0);
        let opts = EllipseOptions::default();
        let arc = Curve::from(Ellipse::new_circle(&k, center, x, y, turn, r, &opts).unwrap());
        let origin = arc.evaluate_point(&k, 0.3).unwrap();
        let d = Extent2d::from_bounds(20.0, 0.0, 110.0, 2.0);
        with_nurb(Surface::from(
            SurfOfExtrusion::new(&k, arc, origin, x.cross(y), d, false).unwrap(),
        ))
    }

    /// The failed tests of the surface of extrusion itself.
    fn extrusion_failures(s: &Surface) -> BTreeSet<u64> {
        let (_, failed) = failures(s, 2);
        let own = failed.iter().filter(|f| f.0 == SURF_OF_EXTRUSION_TYPE);
        own.map(|f| f.1).collect()
    }

    /// A true corner round is valid wherever it stands, as built and after rigid moves: its
    /// angle comes back from a point (test 5) and its plane is found again from moved points
    /// (test 9), both rounded at the size of the coordinates and not of the round.
    #[test]
    fn a_corner_round_is_valid_however_far_from_the_origin() {
        let k = Kernel::default();
        for d in [0.0, 1e2, 1e3, 1e4, 1e5] {
            for r in [0.01, 0.1, 1.0, 10.0] {
                let mut s = corner_round(Vec3::new(d, -d, d), r);
                assert_clean(&s);
                for (x, y) in [
                    (Vec3::new(0.6, 0.8, 0.0), Vec3::new(0.0, 0.0, 1.0)),
                    (Vec3::new(0.0, 0.28, 0.96), Vec3::new(1.0, 0.0, 0.0)),
                    (Vec3::new(0.48, 0.6, 0.64), Vec3::new(-0.8, 0.6, 0.0)),
                ] {
                    let turn = Axis2Placement::new(Vec3::new(d / 3.0, d / 7.0, -d / 9.0), x, y);
                    s.transform(&k, &turn, None).unwrap();
                    assert_eq!(
                        extrusion_failures(&s),
                        BTreeSet::new(),
                        "at {d}, radius {r}"
                    );
                }
            }
        }
    }

    /// What tests 5 and 9 allow is the coordinates' zero, as a length on the surface: 1e-9 at
    /// 1000. Ten times that is refused: a domain that runs past its arc by tests 5, 7 and 25, a
    /// plane point off the arc's plane by test 9 alone. A tenth of it, off the plane, is not.
    #[test]
    fn a_corner_round_wrong_by_more_than_its_coordinates_round_is_refused() {
        let wrong = |change: &dyn Fn(&mut SurfOfExtrusion)| {
            let mut s = corner_round(Vec3::new(1e3, -1e3, 1e3), 0.02);
            let SurfaceKind::SurfOfExtrusion(e) = s.kind_mut() else {
                unreachable!("built as an extrusion")
            };
            change(e);
            extrusion_failures(&s)
        };
        let past = 1e-8 / 0.02 * 180.0 / PI;
        let domain =
            wrong(&|e| e.anal_uv_domain = Extent2d::from_bounds(20.0, 0.0, 110.0 + past, 2.0));
        assert_eq!(domain, BTreeSet::from([5, 7, 25]));
        let off =
            |by: f64| wrong(&move |e| e.set_curve_point(e.curve_point() + e.curve_vec() * by));
        assert_eq!(off(1e-8), BTreeSet::from([9]));
        assert_eq!(off(1e-10), BTreeSet::new());
    }

    #[test]
    fn extrusion_without_extent() {
        let s = extrusion(Vec3::new(0.0, 0.0, 1.0), (1.0, 1.0), None);
        expect(
            &s,
            0,
            &[(
                SURF_OF_EXTRUSION_TYPE,
                3,
                "Analytic Y",
                "m_vAnalUVDomain YLength must be non-zero",
            )],
        );
    }

    #[test]
    fn extrusion_origin_off_the_generator() {
        let s = extrusion(
            Vec3::new(0.0, 0.0, 1.0),
            (0.0, 2.0),
            Some(Point3::new(5.0, 5.0, 5.0)),
        );
        expect(
            &s,
            0,
            &[(
                SURF_OF_EXTRUSION_TYPE,
                8,
                "Origin",
                "m_vOrigin is a point on m_pGenCurve",
            )],
        );
    }

    #[test]
    fn extrusion_planar_curve_point_tolerance_scales_with_coordinates() {
        let k = Kernel::default();
        let shift = 30_000.0;
        let pts = vec![
            CPoint::new(shift, shift, shift, NOW),
            CPoint::new(shift + 100.0, shift + 100.0, shift, NOW),
            CPoint::new(shift + 200.0, shift, shift, NOW),
        ];
        let arc = NlCurve::new(pts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(arc, 3, false));
        let origin = gen.evaluate_point(&k, 0.3).unwrap();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 200.0);
        let mut ext =
            SurfOfExtrusion::new(&k, gen, origin, Vec3::new(0.0, 0.0, 1.0), d, false).unwrap();
        let cp = ext.curve_point();
        // A 1-ULP offset at 30_000 (~3.64e-12 > EFF_ZERO = 1e-12) must still pass Test #9.
        ext.set_curve_point(cp + Vec3::new(0.0, 0.0, 3.7e-12));
        assert_clean(&Surface::from(ext.clone()));
        // A genuinely stale cached curve_point far off the plane still fails Test #9.
        ext.set_curve_point(cp + Vec3::new(0.0, 0.0, 0.1));
        expect(
            &Surface::from(ext),
            0,
            &[(
                SURF_OF_EXTRUSION_TYPE,
                9,
                "Planar",
                "m_vCurvePoint is on plane",
            )],
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
