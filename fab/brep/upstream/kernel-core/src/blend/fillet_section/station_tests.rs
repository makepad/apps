
    use super::super::series::{MAX_E, STORE_E};
    use super::*;
    use crate::blend::fillet_section::interval::Ivl;
    use crate::blend::fillet_section::shared_profile::SharedProfile;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
    use crate::math::Vec2;
    use crate::surface::plane::Plane;

    fn plane(x_axis: Vec3, y_axis: Vec3) -> Surface {
        Surface::from(Plane::new(
            Vec3::ZERO,
            x_axis,
            y_axis,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ))
    }

    /// [`knot_line_turns`]: a rational cylinder's quarter knot (multiplicity 2 on degree 2,
    /// G1) does not turn, at any v; a roof whose two planes meet at the knot turns, down to a
    /// ridge 1e-9 high (a turn of 4e-9, the order of a drafted wall fit's, #21547); a flat
    /// roof does not; a knot under the degree's multiplicity never does.
    #[test]
    fn a_knot_line_turns_only_where_the_face_does() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let col = |x: f64, y: f64, wt: f64| {
            vec![
                CPoint::new(x * wt, y * wt, 0.0, wt),
                CPoint::new(x * wt, y * wt, wt, wt),
            ]
        };
        let cylinder = NlSurface::new(
            vec![
                col(1.0, 0.0, 1.0),
                col(1.0, 1.0, w),
                col(0.0, 1.0, 1.0),
                col(-1.0, 1.0, w),
                col(-1.0, 0.0, 1.0),
            ],
            2,
            1,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let cylinder = Nurbs::of(&BSplineSurface::from_nurb(cylinder, false)).unwrap();
        for v in [0.0, 0.3, 1.0] {
            assert!(!knot_line_turns(&cylinder, 0, 0.5, v), "{v}");
        }
        let roof = |h: f64, degree: usize| {
            let row =
                |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 1.0, z, NOW)];
            let (rows, knots) = if degree == 1 {
                (
                    vec![row(0.0, 0.0), row(0.5, h), row(1.0, 0.0)],
                    vec![0.0, 0.0, 0.5, 1.0, 1.0],
                )
            } else {
                (
                    vec![
                        row(0.0, 0.0),
                        row(0.25, 0.5 * h),
                        row(0.5, h),
                        row(0.75, 0.5 * h),
                        row(1.0, 0.0),
                    ],
                    vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
                )
            };
            let nl = NlSurface::new(rows, degree, 1, knots, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
            Nurbs::of(&BSplineSurface::from_nurb(nl, false)).unwrap()
        };
        for degree in [1, 2] {
            assert!(knot_line_turns(&roof(0.5, degree), 0, 0.5, 0.5), "{degree}");
            assert!(
                knot_line_turns(&roof(1.0e-9, degree), 0, 0.5, 0.5),
                "{degree}"
            );
            assert!(
                !knot_line_turns(&roof(0.0, degree), 0, 0.5, 0.5),
                "{degree}"
            );
        }
        // a simple knot of a degree-2 net is C1 there
        let smooth = NlSurface::new(
            [0.0, 0.3, 0.7, 1.0]
                .iter()
                .map(|&x| {
                    vec![
                        CPoint::new(x, 0.0, x * x, NOW),
                        CPoint::new(x, 1.0, x * x, NOW),
                    ]
                })
                .collect(),
            2,
            1,
            vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let smooth = Nurbs::of(&BSplineSurface::from_nurb(smooth, false)).unwrap();
        assert!(!knot_line_turns(&smooth, 0, 0.5, 0.5));
    }

    #[test]
    fn cubic_bezier_basis_and_derivatives() {
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let k = span(&u, 3, 4, 0.5);
        assert_eq!(k, 3);
        let d = ders_basis(&u, k, 3, 0.5, 2);
        let want0 = [0.125, 0.375, 0.375, 0.125];
        // B' = 3 (B2_{i-1} - B2_i), B2 at 1/2 = [1/4, 1/2, 1/4]
        let want1 = [-0.75, -0.75, 0.75, 0.75];
        // B'' = 6 (B1_{i-2} - 2 B1_{i-1} + B1_i), B1 at 1/2 = [1/2, 1/2]
        let want2 = [3.0, -3.0, -3.0, 3.0];
        for j in 0..4 {
            assert!((d[0][j] - want0[j]).abs() < 1e-15);
            assert!((d[1][j] - want1[j]).abs() < 1e-14);
            assert!((d[2][j] - want2[j]).abs() < 1e-14);
        }
        // the end span continues past the knots
        assert_eq!(span(&u, 3, 4, 1.5), 3);
        assert_eq!(span(&u, 3, 4, -0.5), 3);
        // an interval argument encloses the double one
        let di = ders_basis(&u, k, 3, Ivl::from(0.5), 2);
        for r in 0..=2 {
            for j in 0..4 {
                assert!(di[r][j].lo <= d[r][j] && d[r][j] <= di[r][j].hi);
            }
        }
    }

    /// A plane's partials by its net are the plane's, inside and past its domain.
    #[test]
    fn plane_partials_by_its_net() {
        let k = Kernel::default();
        let s = plane(Vec3::X, Vec3::Y);
        for (u, v) in [(0.5, 0.25), (12.0, -11.0)] {
            let p = surface_partials(&k, &s, Point2::new(u, v), 2).unwrap();
            assert!((vec3(p.at(0, 0)) - Vec3::new(u, v, 0.0)).length() < 1e-12);
            assert!((vec3(p.at(1, 0)) - Vec3::X).length() < 1e-12);
            assert!((vec3(p.at(0, 1)) - Vec3::Y).length() < 1e-12);
            assert!(vec3(p.at(1, 1)).length() < 1e-12);
            assert!(vec3(p.at(2, 0)).length() < 1e-12);
        }
    }

    /// Two planes at a square corner, the ball of radius r on the edge along y: the point
    /// at distance tau r from both is (tau r, y, tau r), its feet (tau r, y, 0) and
    /// (0, y, tau r), linear in tau, and y = L s along the leader.
    #[test]
    fn equal_setback_uses_the_oriented_wedge_and_its_derivative() {
        let tr = Trunc::new(1, 0).unwrap();
        let first = VSer::constant(V3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        });
        let root3 = 3.0_f64.sqrt();
        let mut second = VSer::constant(V3 {
            x: 0.5,
            y: 0.5 * root3,
            z: 0.0,
        });
        let [cosine, sine, _] = &mut second.a;
        cosine.set(1, 0, 1.0);
        sine.set(1, 0, -1.0 / root3);
        let d = 0.2;
        let [radius, _] = equal_setback_radius(&[first, second], [1.0, -1.0], [d; 2], tr).unwrap();
        // The signed cosine is -1/2. The radius is d/sqrt(3), and
        // differentiating its squared constraint gives dr/dq = r/(1-q^2).
        let expected = d / root3;
        assert!((radius.at(0, 0) - expected).abs() < 1.0e-15);
        assert!((radius.at(1, 0) + 4.0 * expected / 3.0).abs() < 1.0e-15);
    }

    /// The offsets of a held distance and angle as a series are the chamfer's own at the wedge
    /// ([`HeldAngle::station_offsets`]), with their derivative, and enclosed over a range.
    #[test]
    fn a_held_angle_uses_the_oriented_wedge_and_its_derivative() {
        let tr = Trunc::new(1, 0).unwrap();
        let normal = |x, y| VSer::constant(V3 { x, y, z: 0.0 });
        // (at the last wedge the angle is below its lean: the distance's offset is negative)
        for (second, [c, s]) in [
            (false, [0.28, 0.96]),
            (true, [0.28, 0.96]),
            (false, [-0.96, 0.28]),
            (true, [-0.96, 0.28]),
        ] {
            let held = HeldAngle {
                distance: 0.4,
                angle: 0.5,
                second,
            };
            let mut turned = normal(c, s);
            let [cosine, sine, _] = &mut turned.a;
            cosine.set(1, 0, s);
            sine.set(1, 0, -c);
            let r = held_angle_radius(&[normal(1.0, 0.0), turned], [1.0, 1.0], held, tr).unwrap();
            let (want, slope) = held.station_offsets(c).unwrap();
            assert_eq!(want[usize::from(second)] > 0.0, c > 0.0);
            for i in 0..2 {
                assert!((r[i].at(0, 0) - want[i]).abs() < 1e-14);
                assert!((r[i].at(1, 0) - s * slope[i]).abs() < 1e-12);
            }
            let wide = |x, y| {
                VSer::constant(V3 {
                    x,
                    y,
                    z: Ivl::from(0.0),
                })
            };
            let normals = [
                wide(Ivl::from(1.0), Ivl::from(0.0)),
                wide(Ivl::new(c - 0.01, c + 0.01), Ivl::new(s - 0.01, s + 0.01)),
            ];
            let r = held_angle_radius(&normals, [1.0, 1.0], held, Trunc::new(0, 0).unwrap());
            for (r, want) in r.unwrap().iter().zip(want) {
                assert!(r.at(0, 0).lo <= want && want <= r.at(0, 0).hi);
            }
        }
    }

    #[test]
    fn equal_setback_encloses_the_radius_only_inside_its_wedge_domain() {
        let tr = Trunc::new(0, 0).unwrap();
        let normal = |x, y| {
            VSer::constant(V3 {
                x,
                y,
                z: Ivl::from(0.0),
            })
        };
        let first = normal(Ivl::from(1.0), Ivl::from(0.0));
        let second = normal(Ivl::new(0.4, 0.6), Ivl::new(0.8, 0.92));
        let d = 0.2;
        let radius = equal_setback_radius(&[first.clone(), second], [1.0, 1.0], [d; 2], tr)
            .unwrap()[0]
            .at(0, 0);
        assert!(radius.lo <= d * (7.0_f64 / 3.0).sqrt());
        assert!(radius.hi >= 2.0 * d);
        // A box reaching the degenerate wedge cannot prove a radius there.
        let second = normal(Ivl::new(0.9, 1.0), Ivl::new(0.0, 0.44));
        assert!(equal_setback_radius(&[first, second], [1.0, 1.0], [d; 2], tr).is_err());
    }

    #[test]
    fn square_corner_station_is_the_closed_form() {
        let k = Kernel::default();
        let f1 = plane(Vec3::X, Vec3::Y); // z = 0, (u, v) = (x, y), normal +z
        let f2 = plane(Vec3::Y, Vec3::Z); // x = 0, (u, v) = (y, z), normal +x
        let (r, len) = (2.0, 5.0);
        let leader =
            BSplineCurve::create_line_segment(3, Vec3::new(r, 0.0, r), Vec3::new(r, len, r))
                .unwrap();
        let s = 0.3;
        let y = len * s;
        let tr = Trunc::new(1, 3).unwrap();
        let st = gn_solve_station(
            &k,
            [&f1, &f2],
            &leader,
            s,
            [r + 0.1, y - 0.2, y + 0.1, r - 0.3],
            [r, r],
            [1.0, 1.0],
            tr,
            1e-12,
        )
        .unwrap();
        let want_x = [r, y, y, r];
        for q in 0..4 {
            assert!((st.x[q].c[0][0] - want_x[q]).abs() < 1e-12, "{q}");
        }
        // d/d eps: u1 = x = tau r, v2 = z = tau r; d/d sigma: v1 = u2 = y = L s
        assert!((st.x[0].c[0][1] - r).abs() < 1e-12);
        assert!((st.x[3].c[0][1] - r).abs() < 1e-12);
        assert!((st.x[1].c[1][0] - len).abs() < 1e-12);
        assert!((st.x[2].c[1][0] - len).abs() < 1e-12);
        // everything else vanishes: the feet are linear in tau and in s
        for q in 0..4 {
            for i in 0..=1 {
                for e in 0..=3 {
                    if i + e >= 2 || (i, e) == (0, 1) && (q == 1 || q == 2) {
                        assert!(st.x[q].c[i][e].abs() < 1e-11, "{q} {i} {e}");
                    }
                }
            }
        }
        // the feet: F1 = (tau r, y, 0), F2 = (0, y, tau r)
        let f = |face: usize, i: usize, e: usize| {
            Vec3::new(
                st.f[face].a[0].c[i][e],
                st.f[face].a[1].c[i][e],
                st.f[face].a[2].c[i][e],
            )
        };
        assert!((f(0, 0, 0) - Vec3::new(r, y, 0.0)).length() < 1e-12);
        assert!((f(1, 0, 0) - Vec3::new(0.0, y, r)).length() < 1e-12);
        assert!((f(0, 0, 1) - Vec3::new(r, 0.0, 0.0)).length() < 1e-12);
        assert!((f(1, 0, 1) - Vec3::new(0.0, 0.0, r)).length() < 1e-12);
        assert!((f(0, 1, 0) - Vec3::new(0.0, len, 0.0)).length() < 1e-12);
        assert!(f(0, 0, 2).length() < 1e-11 && f(1, 0, 3).length() < 1e-11);
    }

    #[test]
    fn singular_system_is_refused() {
        let a = [
            [1.0, 2.0, 0.0, 0.0],
            [2.0, 4.0, 0.0, 0.0],
            [0.0; 4],
            [0.0; 4],
        ];
        assert!(solve4(&a, &[1.0; 4]).is_err());
        let a = [
            [2.0, 0.0, 0.0, 1.0],
            [0.0, 3.0, 0.0, 0.0],
            [0.0, 0.0, 4.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
        ];
        let y = solve4(&a, &[3.0, 3.0, 4.0, 2.0]).unwrap();
        for (yi, w) in y.iter().zip([1.0, 1.0, 1.0, 1.0]) {
            assert!((yi - w).abs() < 1e-15);
        }
    }

    /// `sm_SidedSpan` (3bc54a4): on a knot line the piece before it or after it, the
    /// span `sm_Span` finds elsewhere (a cubic knot vector with a double inner knot at 1).
    #[test]
    fn a_sided_span_takes_the_piece_on_its_side() {
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0];
        let (p, n) = (3, 6);
        assert_eq!(span(&u, p, n, 1.0), 5);
        assert_eq!(sided_span(&u, p, n, 1.0, 0), 5);
        assert_eq!(sided_span(&u, p, n, 1.0, 1), 5);
        assert_eq!(sided_span(&u, p, n, 1.0, -1), 3);
        assert_eq!(sided_span(&u, p, n, 1.0 + 1e-10, -1), 3);
        assert_eq!(sided_span(&u, p, n, 1.0 - 1e-10, 1), 5);
        assert_eq!(sided_span(&u, p, n, 0.5, -1), 3);
        assert_eq!(sided_span(&u, p, n, 1.5, 1), 5);
    }

    /// The double next to `x` towards +inf (`x` finite).
    fn next_up(x: f64) -> f64 {
        if x == 0.0 {
            f64::from_bits(1)
        } else if x > 0.0 {
            f64::from_bits(x.to_bits() + 1)
        } else {
            f64::from_bits(x.to_bits() - 1)
        }
    }

    fn next_down(x: f64) -> f64 {
        -next_up(-x)
    }

    /// The exact result `x` of an operation as its double `s` and the sign of `x - s`:
    /// the double at or below it, and the one at or above it.
    fn bracket(s: f64, sign: f64) -> (f64, f64) {
        if sign > 0.0 {
            (s, next_up(s))
        } else if sign < 0.0 {
            (next_down(s), s)
        } else {
            (s, s)
        }
    }

    fn sum(a: f64, b: f64) -> (f64, f64) {
        let s = a + b;
        let bb = s - a;
        bracket(s, (a - (s - bb)) + (b - bb))
    }

    fn product(a: f64, b: f64) -> (f64, f64) {
        let p = a * b;
        bracket(p, a.mul_add(b, -p))
    }

    fn quotient(a: f64, b: f64) -> (f64, f64) {
        let q = a / b;
        // a - q b exactly, and a / b - q = (a - q b) / b
        let r = (-q).mul_add(b, a);
        bracket(q, r * b.signum())
    }

    /// Intervals with the tightest outward rounding there is (IEEE 754 directed
    /// rounding): each end is the double next to the exact result on its side, or the
    /// result itself when it is a double. An enclosure that holds under it holds by
    /// construction, not by spare width.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Directed {
        lo: f64,
        hi: f64,
    }

    impl Directed {
        fn hull(c: [(f64, f64); 4]) -> Self {
            let lo = c.iter().map(|x| x.0).fold(f64::INFINITY, f64::min);
            let hi = c.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
            Self { lo, hi }
        }
    }

    impl core::ops::Add for Directed {
        type Output = Self;
        fn add(self, b: Self) -> Self {
            Self {
                lo: sum(self.lo, b.lo).0,
                hi: sum(self.hi, b.hi).1,
            }
        }
    }

    impl core::ops::Sub for Directed {
        type Output = Self;
        fn sub(self, b: Self) -> Self {
            Self {
                lo: sum(self.lo, -b.hi).0,
                hi: sum(self.hi, -b.lo).1,
            }
        }
    }

    impl core::ops::Mul for Directed {
        type Output = Self;
        fn mul(self, b: Self) -> Self {
            let (a, c) = (self, b);
            Self::hull([
                product(a.lo, c.lo),
                product(a.lo, c.hi),
                product(a.hi, c.lo),
                product(a.hi, c.hi),
            ])
        }
    }

    impl core::ops::Div for Directed {
        type Output = Self;
        fn div(self, b: Self) -> Self {
            assert!(b.lo > 0.0 || b.hi < 0.0, "a divisor holding 0");
            let a = self;
            Self::hull([
                quotient(a.lo, b.lo),
                quotient(a.lo, b.hi),
                quotient(a.hi, b.lo),
                quotient(a.hi, b.hi),
            ])
        }
    }

    impl GnScalar for Directed {
        type Storage = [[Self; STORE_E + 1]; MAX_S + 1];
        fn of(d: f64) -> Self {
            Self { lo: d, hi: d }
        }
        fn is_positive(self) -> bool {
            self.lo > 0.0
        }
        fn sqrt(self) -> Self {
            // sqrt is correctly rounded: a step outward holds the exact root
            Self {
                lo: next_down(self.lo.max(0.0).sqrt()),
                hi: next_up(self.hi.sqrt()),
            }
        }
    }

    /// An exact dyadic rational `m 2^e`: every double is one, and sums and products of a
    /// few doubles near 1 stay one in an `i128`.
    #[derive(Clone, Copy, Debug)]
    struct Dyadic {
        m: i128,
        e: i32,
    }

    impl Dyadic {
        fn of(x: f64) -> Self {
            assert!(x.is_finite());
            let bits = x.to_bits();
            let biased = ((bits >> 52) & 0x7ff) as i32;
            let frac = i128::from(bits & ((1_u64 << 52) - 1));
            let (m, e) = if biased == 0 {
                (frac, -1074)
            } else {
                (frac | (1_i128 << 52), biased - 1075)
            };
            if m == 0 {
                return Self { m: 0, e: 0 };
            }
            // odd m: the least exponent for the number
            let z = m.trailing_zeros();
            Self {
                m: if bits >> 63 == 1 { -(m >> z) } else { m >> z },
                e: e + z as i32,
            }
        }

        /// `m 2^(self.e - e)`, for `e <= self.e`.
        fn scaled(self, e: i32) -> i128 {
            if self.m == 0 {
                return 0;
            }
            let s = u32::try_from(self.e - e).unwrap();
            assert!(s < 126, "out of the i128 range");
            self.m.checked_mul(1_i128 << s).unwrap()
        }

        fn sub(self, b: Self) -> Self {
            let e = match (self.m, b.m) {
                (0, _) => b.e,
                (_, 0) => self.e,
                _ => self.e.min(b.e),
            };
            Self {
                m: self.scaled(e).checked_sub(b.scaled(e)).unwrap(),
                e,
            }
        }

        fn mul(self, b: Self) -> Self {
            Self {
                m: self.m.checked_mul(b.m).unwrap(),
                e: self.e + b.e,
            }
        }
    }

    /// `[lo, hi]` holds `n / d` (`d > 0`) exactly: `lo d <= n <= hi d`.
    fn holds(lo: f64, hi: f64, n: Dyadic, d: Dyadic) -> bool {
        assert!(d.m > 0);
        n.sub(Dyadic::of(lo).mul(d)).m >= 0 && Dyadic::of(hi).mul(d).sub(n).m >= 0
    }

    /// #2559: the basis' knot differences are intervals rounded outward from the knots,
    /// not the rounded double difference as a point. On `[a, a, b, b]` the linear basis at
    /// `x` is `(b - x) / D` and `(x - a) / D`, its derivatives `-1 / D` and `1 / D`, with
    /// `D = b - a` exactly. With `a = 0.7`, `b = 3.47`, `fl(b - a)` is 2.2e-16 above `D`,
    /// and the reciprocal step of a tight interval division from it misses `1 / D`.
    /// Under the tightest outward rounding every enclosure holds the exact value (checked
    /// in exact rational arithmetic), so the crate's `Ivl`, which rounds wider, holds it by
    /// construction too.
    #[test]
    fn the_basis_encloses_its_exact_values_under_the_tightest_rounding() {
        fn check<T: GnScalar>(a: f64, b: f64, x: f64, ends: impl Fn(T) -> (f64, f64)) {
            let u = [a, a, b, b];
            let k = span(&u, 1, 2, x);
            assert_eq!(k, 1);
            let n = ders_basis(&u, k, 1, T::of(x), 1);
            let d = Dyadic::of(b).sub(Dyadic::of(a));
            let one = Dyadic::of(1.0);
            let want = [
                [
                    Dyadic::of(b).sub(Dyadic::of(x)),
                    Dyadic::of(x).sub(Dyadic::of(a)),
                ],
                [Dyadic::of(0.0).sub(one), one],
            ];
            for (r, (row, want_row)) in n.iter().zip(&want).enumerate() {
                for (j, (&v, &w)) in row.iter().zip(want_row).enumerate() {
                    let (lo, hi) = ends(v);
                    assert!(
                        holds(lo, hi, w, d),
                        "a = {a:?}, b = {b:?}, x = {x:?}: N^({r})_{j} = [{lo:?}, {hi:?}]"
                    );
                }
            }
        }
        // the issue's knots first, then knots in [1/4, 2) a span of [0.1, 3.1) apart
        let mut cases = vec![(0.7, 3.47)];
        let mut state = 0x2559_u64;
        let mut unit = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1_u64 << 53) as f64
        };
        for _ in 0..2000 {
            let a = 0.25 + 1.75 * unit();
            cases.push((a, a + 0.1 + 3.0 * unit()));
        }
        let mut inexact = 0;
        for (a, b) in cases {
            if Dyadic::of(b - a).sub(Dyadic::of(b).sub(Dyadic::of(a))).m != 0 {
                inexact += 1;
            }
            let x = 0.5 * (a + b);
            check::<Directed>(a, b, x, |v| (v.lo, v.hi));
            check::<Ivl>(a, b, x, |v| (v.lo, v.hi));
        }
        // 554 of the 2001 differences are not doubles: the case the construction is for
        assert_eq!(inexact, 554);
    }

    /// [`GnIncremental`] fed as the feet's Taylor models feed it (x filled in order by
    /// order, each order evaluated with the lower ones' coefficients set and its own 0,
    /// then one whole evaluation), against [`gn_evaluate_vn`] at each call: equal bit for
    /// bit. Returns the positions it computed and those the whole evaluations compute, and
    /// whether each face's offset (by `r`) is the joint expansion ([`offset_near_focal`]).
    fn incremental_matches_whole<T: GnScalar + PartialEq + core::fmt::Debug>(
        mk: impl Fn(f64) -> T,
        s: usize,
        e: usize,
        n: usize,
        law: bool,
        hold: bool,
        r: [f64; 2],
    ) -> (u64, u64, [bool; 2]) {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 11) as f64 / (1_u64 << 53) as f64 - 0.5
        };
        let mut v3 = |base: [f64; 3]| V3 {
            x: mk(base[0] + 0.3 * next()),
            y: mk(base[1] + 0.3 * next()),
            z: mk(base[2] + 0.3 * next()),
        };
        let mut faces = [Partials::default(), Partials::default()];
        for (f, pf) in faces.iter_mut().enumerate() {
            let sgn = if f == 0 { 1.0 } else { -1.0 };
            for a in 0..=MAX_K {
                for b in 0..=(MAX_K - a) {
                    let base = match (a, b) {
                        (1, 0) => [1.0, 0.0, 0.0],
                        (0, 1) => [0.0, sgn, 0.2],
                        _ => [0.0; 3],
                    };
                    pf.set(a, b, v3(base));
                }
            }
        }
        let mut ser = |c0: f64| {
            let mut x = Ser::constant(mk(c0));
            for i in 0..=MAX_S {
                for k in 0..=MAX_E {
                    if i + k > 0 {
                        x.set(i, k, mk(next()));
                    }
                }
            }
            x
        };
        let leader = VSer {
            a: [ser(0.1), ser(0.2), ser(0.3)],
        };
        let tangent = VSer {
            a: [ser(0.0), ser(0.6), ser(0.8)],
        };
        let law_ser = ser(0.7);
        let [p0, p1] = &faces;
        let sys = GnSystem {
            p: [p0, p1],
            leader,
            tangent,
            r,
            side: [1.0, -1.0],
            hold,
            law: law.then_some(&law_ser),
            rule: None,
        };
        let near = [
            offset_near_focal(p0, offset_d0(&sys, r[0], 1.0)),
            offset_near_focal(p1, offset_d0(&sys, r[1], -1.0)),
        ];
        let tr = Trunc::new(s, e).unwrap();
        let mut sx = [0.3, -0.2, 0.1, 0.4].map(|c| Ser::constant(mk(c)));
        let mut inc = GnIncremental::new(&sys);
        let mut whole = 0_u64;
        let eps_solved = if n >= 1 { e.min(n - 1) } else { e };
        for tot in 1..=(s + e) {
            let eps = eps_solved.min(tot);
            if tot > s + eps {
                continue;
            }
            let at = tr.computing(tot, eps);
            let want = gn_evaluate_vn(&sys, &sx, at).unwrap();
            whole += u64::from(at.computed_mask().count_ones());
            assert_eq!(inc.evaluate(&sx, at).unwrap(), want, "order {tot}");
            for i in 0..=s.min(tot) {
                let kk = tot - i;
                if kk > e || (n >= 1 && kk >= n) {
                    continue;
                }
                for xc in &mut sx {
                    xc.set(i, kk, mk(0.2 * next()));
                }
            }
        }
        let want = gn_evaluate_vn(&sys, &sx, tr).unwrap();
        whole += u64::from(tr.computed_mask().count_ones());
        assert_eq!(inc.evaluate(&sx, tr).unwrap(), want, "whole");
        // nothing changed: nothing to compute, the same values
        let before = inc.computed();
        assert_eq!(inc.evaluate(&sx, tr).unwrap(), want, "again");
        assert_eq!(inc.computed(), before);
        // a changed lower coefficient: computed again from it
        sx[1].set(1, 0, mk(0.05));
        assert_eq!(
            inc.evaluate(&sx, tr).unwrap(),
            gn_evaluate_vn(&sys, &sx, tr).unwrap()
        );
        (before, whole, near)
    }

    #[test]
    fn seeded_newton_residual_matches_the_point_evaluation() {
        let (n, u, v, ku, kv) = cylinder_at();
        let curved = nurbs_partials::<f64>(&n, ku, kv, u, v, 2);
        let flat = surface_partials(
            &Kernel::default(),
            &plane(Vec3::X, Vec3::Y),
            Point2::new(0.4, 0.7),
            2,
        )
        .unwrap();
        let sx = [u, v, 0.4, 0.7].map(Ser::constant);
        let law = Ser::constant(0.85);
        for (law, rule) in [
            (None, None),
            (Some(&law), None),
            (None, Some(StationRule::EqualSetback([0.75; 2]))),
        ] {
            let sys = GnSystem {
                p: [&curved, &flat],
                leader: VSer::constant(V3 {
                    x: 0.3,
                    y: 0.4,
                    z: 0.5,
                }),
                tangent: VSer::constant(V3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                }),
                r: [9.99, 1.25],
                side: [-1.0, 1.0],
                hold: false,
                law,
                rule,
            };
            let (point, _) = gn_evaluate(&sys, &sx, Trunc::new(0, 0).unwrap()).unwrap();
            let (residual, _) = gn_linearize(&sys, &sx).unwrap();
            assert_eq!(
                residual.map(f64::to_bits),
                point.map(|g| g.at(0, 0).to_bits())
            );
        }
    }

    #[test]
    fn incremental_evaluation_is_the_whole_one_bit_for_bit() {
        let tm = |v: f64| {
            crate::blend::fillet_section::feet_tm::Ft::from_points(&[v, 0.01 * v, -0.005 * v])
        };
        // the enclosures' offsets taken both ways: as the sum (far from a focal distance)
        // and as the joint expansion (#19306)
        let mut seen = [false; 2];
        for (s, e, n) in [(3, 2, 2), (2, 3, 2), (3, 0, 0), (2, 2, 0), (4, 1, 1)] {
            for (law, hold) in [(false, false), (true, false), (false, true)] {
                for r in [[0.5, 0.75], [8.0, 12.0]] {
                    incremental_matches_whole(|v| v, s, e, n, law, hold, r);
                    let (_, _, ni) = incremental_matches_whole(Ivl::from, s, e, n, law, hold, r);
                    let (_, _, nt) = incremental_matches_whole(tm, s, e, n, law, hold, r);
                    for near in ni.into_iter().chain(nt) {
                        if let Some(x) = seen.get_mut(usize::from(near)) {
                            *x = true;
                        }
                    }
                }
            }
        }
        assert_eq!(seen, [true, true]);
    }

    /// The work counter of the feet's Taylor models: their order-by-order evaluations
    /// compute each coefficient of G at most twice (at its order with its own 0, and once
    /// it is set), not again at every later order.
    #[test]
    fn incremental_evaluation_computes_each_order_once() {
        // the certificate's orders: order 3 in sigma, 2 in eps, the jets of order 2 the
        // faces'
        let (inc, whole, _) = incremental_matches_whole(|v| v, 3, 2, 2, false, false, [0.5, 0.75]);
        let full = u64::from(Trunc::new(3, 2).unwrap().computed_mask().count_ones());
        assert_eq!(full, 12);
        assert!(
            inc <= 2 * full,
            "{inc} computed, at most twice each of {full}"
        );
        assert_eq!((inc, whole), (19, 35));
    }

    #[test]
    fn an_order_past_the_series_is_a_typed_failure() {
        let k = Kernel::default();
        let s = plane(Vec3::X, Vec3::Y);
        let error = surface_partials(&k, &s, Point2::new(0.5, 0.5), MAX_K + 1).unwrap_err();
        assert_eq!(
            error,
            SolidError::blend(
                OP,
                BlendFailure::SectionUnsupported(SectionLimit::OrderPastSeries {
                    order: MAX_K + 1,
                    most: MAX_K
                })
            )
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A constant Cartesian coordinate has zero derivative, even on a short
    /// span and after rational quotient conversion. The short span is the
    /// continuation after a double knot; keep that piece just below v=1 too.
    #[test]
    fn short_span_homogeneous_differences_preserve_constant_coordinate() {
        let end = 1.00002_f64;
        let u = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0, end, end, end];
        let mut pw = Vec::new();
        for i in 0..3 {
            let w = if i == 1 { 0.5 } else { 1.0 };
            for j in 0..5 {
                pw.extend_from_slice(&[f64::from(i) * w, 19.123456789 * w, f64::from(j) * w, w]);
            }
        }
        let n = Nurbs {
            p: 2,
            q: 2,
            nu: 3,
            nv: 5,
            u,
            v,
            pw,
        };
        let mut mirrored = Vec::new();
        for j in 0..n.nv {
            for i in 0..n.nu {
                let at = 4 * (i * n.nv + j);
                mirrored.extend_from_slice(&n.pw[at..at + 4]);
            }
        }
        let m = Nurbs {
            p: n.q,
            q: n.p,
            nu: n.nv,
            nv: n.nu,
            u: n.v.clone(),
            v: n.u.clone(),
            pw: mirrored,
        };
        for t in [1.0 - 5e-13, 1.0, 1.0 + 5e-13, 1.00001] {
            for (net, ku, kv, u, v, a, b) in
                [(&n, 2, 4, 0.6945, t, 0, 1), (&m, 4, 2, t, 0.6945, 1, 0)]
            {
                let p0 = nurbs_partials::<f64>(net, ku, kv, u, v, 0);
                let f = nurbs_partials::<f64>(net, ku, kv, u, v, 3);
                let e = nurbs_partials::<Ivl>(net, ku, kv, Ivl::from(u), Ivl::from(v), 3);
                assert_eq!(p0.at(0, 0), f.at(0, 0));
                for (p, q) in [(a, b), (1, 1), (2 * a, 2 * b), (3 * a, 3 * b)] {
                    let actual = f.at(p, q).y;
                    let bound = e.at(p, q).y;
                    assert!(actual.abs() < 1e-12, "{p},{q} at {t}: {actual}");
                    assert!(
                        bound.lo <= 0.0 && 0.0 <= bound.hi,
                        "{p},{q} at {t}: {bound:?}"
                    );
                }
                let want = 2.0 / (end - 1.0);
                let z = f.at(a, b).z;
                let iz = e.at(a, b).z;
                assert!((z - want).abs() <= 1e-10 * want);
                assert!(iz.lo <= want && want <= iz.hi);
            }
        }
    }

    /// Solver-level regression and negative controls for #35734: a rational
    /// degree-(2,2) support with a short 2e-5 extension span after a double
    /// knot at v=1 solves cleanly on the pinned continuation piece, while
    /// nearby incompatible-offset (residual > tol) and non-convergent
    /// (residual <= tol, step > `STATION_STEP`) stations still refuse at 50 steps.
    #[test]
    fn short_span_sided_station_converges_and_invalid_stations_refuse() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;

        let k = Kernel::default();
        let end = 1.00002_f64;
        let y0 = 19.123456789_f64;
        let r = [0.5, 0.5];
        let y_off = y0 - r[0];
        let gu = [0.0, 0.5, 1.0];
        let gv = [0.0, 0.5, 1.0, 0.5 * (1.0 + end), end];
        let rows: Vec<Vec<CPoint>> = gu
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let w = if i == 1 { 0.5 } else { 1.0 };
                gv.iter()
                    .map(|&v| CPoint::new(x * w, y0 * w, 0.5 * v * w, w))
                    .collect()
            })
            .collect();
        let nl0 = NlSurface::new(
            rows,
            2,
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, end, end, end],
        )
        .unwrap();
        let f0 = Surface::from(BSplineSurface::from_nurb(nl0, false));
        let f1 = plane(Vec3::Y, Vec3::Z);
        let leader = BSplineCurve::create_line_segment(
            3,
            Vec3::new(0.5, y_off, 0.0),
            Vec3::new(0.5, y_off, 1.0),
        )
        .unwrap();
        let v_star = 1.0 + 5.0e-13;
        let z_star = 0.5 * v_star;
        let s = z_star;
        let seed = [0.5, 1.0 - 1.5e-14, y_off, 0.5 * (1.0 - 1.5e-14)];
        let opts = StationOptions {
            sides: Some([0, 1, 0, 0]),
            pin: Some(seed),
            ..StationOptions::default()
        };
        let tr = Trunc::new(1, 2).unwrap();
        let tol = 1.0e-8;

        // Positive control: converges cleanly on the pinned 2e-5 extension span.
        let (res, steps) = gn_solve_station_with(
            &k,
            [&f0, &f1],
            &leader,
            s,
            seed,
            r,
            [1.0, 1.0],
            tr,
            tol,
            opts,
        );
        let (st, _) = res.expect("short-span sided station must converge");
        assert!(steps <= 5, "expected quick convergence, took {steps} steps");
        let want = [0.5, v_star, y_off, z_star];
        for (q, wq) in want.iter().enumerate() {
            assert!(
                (st.x[q].c[0][0] - wq).abs() < 1.0e-12,
                "foot coord {q}: got {}, want {wq}",
                st.x[q].c[0][0]
            );
        }

        // Helper for parabolic ridge S1(u, v) = (u, y_peak - (u - 0.5)^2, v)
        // offset by +0.5 in +y so max V1.y = y_off - gap < V0.y (no real root).
        let ridge = |gap: f64| {
            let y_peak = y_off - r[1] - gap;
            let ctrl = [
                (-1.0, y_peak - 2.25),
                (0.5, y_peak + 2.25),
                (2.0, y_peak - 2.25),
            ];
            let r_rows: Vec<Vec<CPoint>> = ctrl
                .iter()
                .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 2.0, NOW)])
                .collect();
            let nl = NlSurface::new(
                r_rows,
                2,
                1,
                vec![-1.0, -1.0, -1.0, 2.0, 2.0, 2.0],
                vec![0.0, 0.0, 2.0, 2.0],
            )
            .unwrap();
            Surface::from(BSplineSurface::from_nurb(nl, false))
        };

        // Negative control 1: incompatible offset (gap 1e-5 > tol) must refuse with residual > tol.
        let far_ridge = ridge(1.0e-5);
        let seed_far = [
            0.5 + 4.3e-3,
            1.0 - 1.5e-14,
            0.5 + 4.3e-3,
            0.5 * (1.0 - 1.5e-14),
        ];
        let opts_far = StationOptions {
            sides: Some([0, 1, 0, 0]),
            pin: Some(seed_far),
            ..StationOptions::default()
        };
        let (err_far, steps_far) = gn_solve_station_with(
            &k,
            [&f0, &far_ridge],
            &leader,
            s,
            seed_far,
            r,
            [1.0, -1.0],
            tr,
            tol,
            opts_far,
        );
        assert_eq!(steps_far, 50);
        match err_far.unwrap_err().blend_failure() {
            Some(&BlendFailure::StationDidNotConverge {
                residual: Some(res_val),
                iterations: Some(50),
                ..
            }) => assert!(
                res_val > tol,
                "expected residual > tol ({tol}), got {res_val}"
            ),
            other => panic!("expected StationDidNotConverge with residual > tol, got {other:?}"),
        }

        // Negative control 2: no real root with tiny gap (1e-12 < tol) keeps
        // residual <= tol but genuine step > STATION_STEP; must still refuse at 50 steps.
        let near_ridge = ridge(1.0e-12);
        let seed_near = [
            0.5 + 1.7e-6,
            1.0 - 1.5e-14,
            0.5 + 1.7e-6,
            0.5 * (1.0 - 1.5e-14),
        ];
        let opts_near = StationOptions {
            sides: Some([0, 1, 0, 0]),
            pin: Some(seed_near),
            ..StationOptions::default()
        };
        let (err_near, steps_near) = gn_solve_station_with(
            &k,
            [&f0, &near_ridge],
            &leader,
            s,
            seed_near,
            r,
            [1.0, -1.0],
            tr,
            tol,
            opts_near,
        );
        assert_eq!(steps_near, 50);
        match err_near.unwrap_err().blend_failure() {
            Some(&BlendFailure::StationDidNotConverge {
                residual: Some(res_val),
                step: Some(step_val),
                iterations: Some(50),
                ..
            }) => {
                assert!(
                    res_val <= tol,
                    "expected residual <= tol ({tol}), got {res_val}"
                );
                assert!(
                    step_val > STATION_STEP,
                    "expected step > STATION_STEP ({STATION_STEP}), got {step_val}"
                );
            }
            other => {
                panic!("expected StationDidNotConverge with step > STATION_STEP, got {other:?}")
            }
        }
    }

    /// A cylinder of radius 10 about z (height 20) as its NURBS, a point of it inside a
    /// span, and its spans there.
    fn cylinder_at() -> (Nurbs, f64, f64, usize, usize) {
        let k = Kernel::default();
        let mut cyl = crate::surface::cone::Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            10.0,
            0.0,
            360.0,
            20.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let s = Surface::from(cyl);
        let n = Nurbs::of(&as_b_spline(&k, &s).unwrap().unwrap()).unwrap();
        let (u0, u1) = (knot(&n.u, n.p as isize), knot(&n.u, n.nu as isize));
        let (v0, v1) = (knot(&n.v, n.q as isize), knot(&n.v, n.nv as isize));
        let (u, v) = (u0 + 0.137 * (u1 - u0), 0.5 * (v0 + v1));
        let (ku, kv) = (span(&n.u, n.p, n.nu, u), span(&n.v, n.q, n.nv, v));
        (n, u, v, ku, kv)
    }

    /// The offset `S + d0 N` and its unit normal at `(u, v)` of `n`, in doubles.
    fn offset_point(n: &Nurbs, u: f64, v: f64, d0: f64) -> [f64; 3] {
        let ku = span(&n.u, n.p, n.nu, u);
        let kv = span(&n.v, n.q, n.nv, v);
        let p = nurbs_partials::<f64>(n, ku, kv, u, v, 1);
        let (s, su, sv) = (p.at(0, 0), p.at(1, 0), p.at(0, 1));
        let c = [
            su.y * sv.z - su.z * sv.y,
            su.z * sv.x - su.x * sv.z,
            su.x * sv.y - su.y * sv.x,
        ];
        let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        [
            s.x + d0 * c[0] / l,
            s.y + d0 * c[1] / l,
            s.z + d0 * c[2] / l,
        ]
    }

    /// The offset point's joint expansion ([`offset_taylor`], #16652) is the offset's
    /// Taylor polynomial: on a cylinder of radius 10 offset by -9.99 and by +9.99 (a
    /// cylinder of radius 0.01 or 19.99 about the same axis, the cylinder scaled about it:
    /// every coefficient to degree 6 is the face's own scaled by 0.001 or 1.999 in x and y,
    /// the closed form), the polynomial of degree 6 at
    /// a step of a thousandth of the parameters' range (its remainder, of degree 7, below
    /// 1e-15 there) agrees with `S + d0 N` taken at the
    /// stepped point to 1e-11, lies at the closed-form radius, and the interval expansion
    /// at the same point (thin partials) holds the double one's coefficients to 1e-12.
    #[test]
    fn the_joint_offset_expansion_is_the_offset_point() {
        let (n, u, v, ku, kv) = cylinder_at();
        let deg = 6;
        let pf = nurbs_partials::<f64>(&n, ku, kv, u, v, deg + 1);
        let pi = nurbs_partials::<Ivl>(&n, ku, kv, Ivl::from(u), Ivl::from(v), deg + 1);
        let span_u = knot(&n.u, n.nu as isize) - knot(&n.u, n.p as isize);
        let span_v = knot(&n.v, n.nv as isize) - knot(&n.v, n.q as isize);
        for d0 in [-9.99, 9.99] {
            let w = offset_taylor(&pf, d0, deg).unwrap();
            let wi = offset_taylor(&pi, Ivl::from(d0), deg).unwrap();
            // closed form, every order: the offset cylinder is the cylinder scaled about
            // its axis (z) by k = 0.001 or 1.999, an affine map, so each Taylor
            // coefficient is the face's own, scaled by k in x and y
            let w00 = offset_at(&w, deg, 0, 0);
            let p00 = pf.at(0, 0);
            let kk = det::hypot(w00.x, w00.y) / det::hypot(p00.x, p00.y);
            assert!(
                (kk - 0.001).abs() < 1e-12 || (kk - 1.999).abs() < 1e-12,
                "d0 {d0}: k {kk}"
            );
            let mut fa = 1.0_f64;
            for a in 0..=deg {
                if a > 0 {
                    fa *= a as f64;
                }
                let mut fb = 1.0_f64;
                for b in 0..=(deg - a) {
                    if b > 0 {
                        fb *= b as f64;
                    }
                    let (c, p) = (offset_at(&w, deg, a, b), pf.at(a, b));
                    let want = [kk * p.x / (fa * fb), kk * p.y / (fa * fb), p.z / (fa * fb)];
                    let scale = 1.0 + p.x.abs().max(p.y.abs()).max(p.z.abs()) / (fa * fb);
                    for (x, y) in [c.x, c.y, c.z].iter().zip(want) {
                        assert!(
                            (x - y).abs() < 1e-10 * scale,
                            "d0 {d0} W[{a}][{b}]: {x} against {y}"
                        );
                    }
                }
            }
            for a in 0..=deg {
                for b in 0..=(deg - a) {
                    let (c, ci) = (offset_at(&w, deg, a, b), offset_at(&wi, deg, a, b));
                    for (x, xi) in [(c.x, ci.x), (c.y, ci.y), (c.z, ci.z)] {
                        let slack = 1e-12 * (1.0 + x.abs());
                        assert!(
                            xi.lo - slack <= x && x <= xi.hi + slack,
                            "d0 {d0} W[{a}][{b}] {x} not in {xi:?}"
                        );
                    }
                }
            }
            for (fu, fv) in [(0.001, 0.0), (0.0, 0.001), (-0.0007, 0.0004)] {
                let (du, dv) = (fu * span_u, fv * span_v);
                let mut p = [0.0_f64; 3];
                for a in 0..=deg {
                    for b in 0..=(deg - a) {
                        let c = offset_at(&w, deg, a, b);
                        let m = det::powi(du, a as i32) * det::powi(dv, b as i32);
                        p[0] += c.x * m;
                        p[1] += c.y * m;
                        p[2] += c.z * m;
                    }
                }
                let q = offset_point(&n, u + du, v + dv, d0);
                for (pc, qc) in p.iter().zip(&q) {
                    assert!((pc - qc).abs() < 1e-11, "d0 {d0}: {p:?} against {q:?}");
                }
                let radius = det::hypot(p[0], p[1]);
                let near = |r: f64| (radius - r).abs() < 1e-11;
                assert!(near(0.01) || near(19.99), "d0 {d0}: radius {radius}");
            }
        }
    }

    /// #19306: an enclosure takes the offset point as one expansion only where the offset is
    /// not proved short of a focal distance by [`FOCAL_REACH`], `d0 k <= 1/4` for both
    /// principal curvatures `k` at every point its partials enclose. On
    /// `z = (a u^2 + b v^2) / 2` at its origin (principal curvatures `a` and `b` along +z,
    /// the focal distances `1 / a` and `1 / b`), in intervals and in Taylor models; over a
    /// box of curvatures; for a NaN; on the cylinder of radius 10 as its rational net; and
    /// never for the floating-point jets, which keep the sum.
    #[test]
    fn the_offset_is_one_expansion_only_near_a_focal_distance() {
        fn quadric<T: GnScalar>(mk: impl Fn(f64) -> T, a: T, b: T) -> Partials<T> {
            let v = |x: f64, y: f64| V3 {
                x: mk(x),
                y: mk(y),
                z: mk(0.0),
            };
            let mut p = Partials::default();
            p.set(1, 0, v(1.0, 0.0));
            p.set(0, 1, v(0.0, 1.0));
            p.set(
                2,
                0,
                V3 {
                    z: a,
                    ..v(0.0, 0.0)
                },
            );
            p.set(
                0,
                2,
                V3 {
                    z: b,
                    ..v(0.0, 0.0)
                },
            );
            p
        }
        let tm = <crate::blend::fillet_section::feet_tm::Ft as GnScalar>::of;
        // (a, b, d0, near): near where d0 a or d0 b passes 1/4
        let cases = [
            (1.0, 0.25, 0.2, false),
            (1.0, 0.25, 0.3, true),
            (1.0, 0.25, -3.0, false),
            (1.0, -1.0, 0.2, false),
            (1.0, -1.0, -0.2, false),
            (1.0, -1.0, 0.3, true),
            (1.0, -1.0, -0.3, true),
            // past both focal distances: det(I - 4 d0 W) > 0, but not definite
            (1.0, 1.0, 2.5, true),
            // a plane has none
            (0.0, 0.0, 1.0e6, false),
        ];
        for (a, b, d0, near) in cases {
            let pi = quadric(Ivl::from, Ivl::from(a), Ivl::from(b));
            assert_eq!(offset_near_focal(&pi, Ivl::from(d0)), near, "{a} {b} {d0}");
            let pt = quadric(tm, tm(a), tm(b));
            assert_eq!(offset_near_focal(&pt, tm(d0)), near, "{a} {b} {d0}");
            assert!(
                !offset_near_focal(&quadric(|x| x, a, b), d0),
                "{a} {b} {d0}"
            );
        }
        // over a box of curvatures a in [0.8, 1.2]: 0.2 is short of a quarter of the way for
        // every one, 0.22 only for some (the middle's 1 among them)
        let pb = quadric(Ivl::from, Ivl::new(0.8, 1.2), Ivl::from(0.25));
        assert!(!offset_near_focal(&pb, Ivl::from(0.2)));
        assert!(offset_near_focal(&pb, Ivl::from(0.22)));
        let pi = quadric(Ivl::from, Ivl::from(1.0), Ivl::from(0.25));
        assert!(offset_near_focal(&pi, Ivl::from(f64::NAN)));
        // the cylinder of radius 10: toward its axis, near past 2.5; away from it, never
        let (n, u, v, ku, kv) = cylinder_at();
        let pc = nurbs_partials::<Ivl>(&n, ku, kv, Ivl::from(u), Ivl::from(v), 2);
        let pf = nurbs_partials::<f64>(&n, ku, kv, u, v, 1);
        let (s, su, sv) = (pf.at(0, 0), pf.at(1, 0), pf.at(0, 1));
        let outward = (su.y * sv.z - su.z * sv.y) * s.x + (su.z * sv.x - su.x * sv.z) * s.y;
        let toward = if outward > 0.0 { -1.0 } else { 1.0 };
        for (d, near) in [(2.4, false), (2.6, true), (9.99, true)] {
            assert_eq!(offset_near_focal(&pc, Ivl::from(d * toward)), near, "{d}");
            assert!(!offset_near_focal(&pc, Ivl::from(-d * toward)), "{d}");
        }
    }

    /// The root cause of #16652: near a face's focal distance the offset point moves far
    /// slower than the face's point (a cylinder of radius 10 offset by 9.99 toward its axis:
    /// a thousandth as fast), and the offset's enclosure must keep that. A foot whose
    /// first s-coefficient is an interval of half width w gives the offset's first
    /// coefficient a width of `2 w |W_u|` (closed form: `W_u` the offset's own u-partial,
    /// its speed); the joint expansion holds it within twice that. As the sum of the
    /// face's and the normal's expansions (the fork's), it came out `(R + r) / (R - r)`,
    /// about 2000 times, wider, and every order of the certificate's series again.
    #[test]
    fn the_offset_enclosure_keeps_the_focal_cancellation() {
        let (n, u, v, ku, kv) = cylinder_at();
        let pi = nurbs_partials::<Ivl>(&n, ku, kv, Ivl::from(u), Ivl::from(v), MAX_K);
        // the second face: the plane z = 0 by its parameters
        let mut p2 = Partials::<Ivl>::default();
        let iv = |x: f64, y: f64, z: f64| V3 {
            x: Ivl::from(x),
            y: Ivl::from(y),
            z: Ivl::from(z),
        };
        p2.set(1, 0, iv(1.0, 0.0, 0.0));
        p2.set(0, 1, iv(0.0, 1.0, 0.0));
        let pf = nurbs_partials::<f64>(&n, ku, kv, u, v, 2);
        // the side toward the axis
        let (s, su, sv) = (pf.at(0, 0), pf.at(1, 0), pf.at(0, 1));
        let outward = (su.y * sv.z - su.z * sv.y) * s.x + (su.z * sv.x - su.x * sv.z) * s.y;
        let side = if outward > 0.0 { -1.0 } else { 1.0 };
        let r = 9.99;
        let w_u = offset_at(&offset_taylor(&pf, r * side, 1).unwrap(), 1, 1, 0);
        let zero = Ser::constant(Ivl::from(0.0));
        let sys = GnSystem {
            p: [&pi, &p2],
            leader: VSer {
                a: [zero.clone(), zero.clone(), zero.clone()],
            },
            tangent: VSer {
                a: [zero.clone(), zero.clone(), zero],
            },
            r: [r, 1.0],
            side: [side, 1.0],
            hold: true,
            law: None,
            rule: None,
        };
        let half = 1e-6;
        let mut xu = Ser::constant(Ivl::from(u));
        xu.set(1, 0, Ivl::new(1.0 - half, 1.0 + half));
        let x = [
            xu,
            Ser::constant(Ivl::from(v)),
            Ser::constant(Ivl::from(0.0)),
            Ser::constant(Ivl::from(0.0)),
        ];
        let (_, _, vv, _) = gn_evaluate_vn(&sys, &x, Trunc::new(1, 0).unwrap()).unwrap();
        for (c, wc) in vv.a.iter().zip([w_u.x, w_u.y, w_u.z]) {
            let got = c.at(1, 0);
            let width = got.hi - got.lo;
            let closed = 2.0 * half * wc.abs();
            assert!(
                width <= 2.0 * closed + 1e-12,
                "width {width:e} against the closed form's {closed:e}"
            );
        }
    }

    #[test]
    fn partials_with_order_matches_default_and_grows() {
        let mut small = Partials::<Ivl>::with_order(2);
        let mut full = Partials::<Ivl>::default();
        let v = V3 {
            x: Ivl::new(1.0, 2.0),
            y: Ivl::new(-3.0, 4.0),
            z: Ivl::from(0.5),
        };
        small.set(1, 1, v);
        full.set(1, 1, v);
        assert_eq!(small, full);
        assert_eq!(small.at(3, 0), full.at(3, 0));
        // Writing past the initial order grows the table transparently.
        small.set(4, 2, v);
        full.set(4, 2, v);
        assert_eq!(small, full);
        assert_eq!(small.at(4, 2), v);
    }

    #[test]
    fn point_and_dual_evaluators_match_series_bit_for_bit() {
        fn check_scalar<T: GnScalar + PartialEq + core::fmt::Debug>(
            mk: impl Fn(f64) -> T,
            r: [f64; 2],
            law: bool,
            rule: Option<StationRule>,
        ) {
            let mut seed = 0x517c_c1b7_2722_0a95_u64;
            let mut next = move || {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (seed >> 11) as f64 / (1_u64 << 53) as f64 - 0.5
            };
            let mut v3 = |base: [f64; 3]| V3 {
                x: mk(base[0] + 0.25 * next()),
                y: mk(base[1] + 0.25 * next()),
                z: mk(base[2] + 0.25 * next()),
            };
            let mut faces = [Partials::with_order(2), Partials::with_order(2)];
            for (f, pf) in faces.iter_mut().enumerate() {
                let sgn = if f == 0 { 1.0 } else { -1.0 };
                for a in 0..=2 {
                    for b in 0..=(2 - a) {
                        let base = match (a, b) {
                            (1, 0) => [1.0, 0.0, 0.0],
                            (0, 1) => [0.0, sgn, 0.2],
                            _ => [0.0; 3],
                        };
                        pf.set(a, b, v3(base));
                    }
                }
            }
            let leader = VSer::constant(v3([0.1, 0.2, 0.3]));
            let tangent = VSer::constant(v3([0.0, 0.6, 0.8]));
            let law_ser = Ser::constant(mk(0.85));
            let [p0, p1] = &faces;
            let sys = GnSystem {
                p: [p0, p1],
                leader,
                tangent,
                r,
                side: [1.0, -1.0],
                hold: false,
                law: law.then_some(&law_ser),
                rule,
            };
            let sx = [0.1, 0.2, 0.3, 0.4].map(|c| Ser::constant(mk(c)));
            // Point evaluation (Trunc(0, 0)): exact match with gn_evaluate.
            let (g_ref, _) = gn_evaluate(&sys, &sx, Trunc::new(0, 0).unwrap()).unwrap();
            let g_pt = gn_evaluate_point_ref(
                sys.p,
                &sx.each_ref().map(|c| c.at(0, 0)),
                &sys.leader,
                &sys.tangent,
                sys.r,
                sys.side,
                sys.law,
                sys.rule,
            )
            .unwrap();
            assert_eq!(g_pt, g_ref.each_ref().map(|gi| gi.at(0, 0)));

            // Linearize / Jacobian (Trunc(0, 1), hold = true): exact match with gn_evaluate.
            let mut held = sys.clone();
            held.hold = true;
            let tr01 = Trunc::new(0, 1).unwrap();
            let mut want_res = [T::of(0.0); 4];
            let mut want_jac = [[T::of(0.0); 4]; 4];
            for j in 0..4 {
                let mut sxj = sx.clone();
                sxj[j].set(0, 1, T::of(1.0));
                let (gj, _) = gn_evaluate(&held, &sxj, tr01).unwrap();
                if j == 0 {
                    want_res = gj.each_ref().map(|gi| gi.at(0, 0));
                }
                for row in 0..4 {
                    want_jac[row][j] = gj[row].at(0, 1);
                }
            }
            let (got_res, got_jac) = gn_linearize_ref(
                sys.p,
                &sx.each_ref().map(|c| c.at(0, 0)),
                &sys.leader,
                &sys.tangent,
                sys.r,
                sys.side,
                sys.law,
                sys.rule,
            )
            .unwrap();
            assert_eq!(got_res, want_res);
            assert_eq!(got_jac, want_jac);
        }
        let tm = |v: f64| {
            crate::blend::fillet_section::feet_tm::Ft::from_points(&[v, 0.01 * v, -0.004 * v])
        };
        let iv = |v: f64| Ivl::new(v - 1e-4, v + 1e-4);
        let setback = Some(StationRule::EqualSetback([0.4; 2]));
        let two = Some(StationRule::EqualSetback([0.4, 0.25]));
        let angle = Some(StationRule::HeldAngle(HeldAngle {
            distance: 0.4,
            angle: 0.05,
            second: true,
        }));
        let shared = Some(StationRule::SharedProfile(SharedProfile::sample()));
        for (r, law, rule) in [
            ([0.5, 0.75], false, None),
            ([8.0, 12.0], false, None),
            ([0.5, 0.75], true, None),
            ([8.0, 12.0], true, None),
            ([0.5, 0.75], false, setback),
            ([0.5, 0.75], false, two),
            ([0.5, 0.75], false, angle),
            ([0.5, 0.75], false, shared),
            ([8.0, 12.0], false, shared),
        ] {
            check_scalar(|v| v, r, law, rule);
            check_scalar(iv, r, law, rule);
            check_scalar(tm, r, law, rule);
        }
    }

    #[test]
    fn incremental_evaluate_g_and_into_fv_match_whole_bit_for_bit() {
        fn run<T: GnScalar + PartialEq + core::fmt::Debug>(
            mk: impl Fn(f64) -> T,
            s: usize,
            e: usize,
            n: usize,
            r: [f64; 2],
        ) {
            let mut seed = 0x1234_5678_9abc_def0_u64;
            let mut next = move || {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (seed >> 11) as f64 / (1_u64 << 53) as f64 - 0.5
            };
            let mut v3 = |base: [f64; 3]| V3 {
                x: mk(base[0] + 0.25 * next()),
                y: mk(base[1] + 0.25 * next()),
                z: mk(base[2] + 0.25 * next()),
            };
            let mut faces = [Partials::default(), Partials::default()];
            for (f, pf) in faces.iter_mut().enumerate() {
                let sgn = if f == 0 { 1.0 } else { -1.0 };
                for a in 0..=MAX_K {
                    for b in 0..=(MAX_K - a) {
                        let base = match (a, b) {
                            (1, 0) => [1.0, 0.0, 0.0],
                            (0, 1) => [0.0, sgn, 0.2],
                            _ => [0.0; 3],
                        };
                        pf.set(a, b, v3(base));
                    }
                }
            }
            let mut ser = |c0: f64| {
                let mut x = Ser::constant(mk(c0));
                for i in 0..=s {
                    x.set(i, 0, mk(if i == 0 { c0 } else { 0.1 * next() }));
                }
                x
            };
            let [p0, p1] = &faces;
            let sys = GnSystem {
                p: [p0, p1],
                leader: VSer {
                    a: [ser(0.1), ser(0.2), ser(0.3)],
                },
                tangent: VSer {
                    a: [ser(0.0), ser(0.6), ser(0.8)],
                },
                r,
                side: [1.0, -1.0],
                hold: false,
                law: None,
                rule: None,
            };
            let tr = Trunc::new(s, e).unwrap();
            let mut sx = [0.3, -0.2, 0.1, 0.4].map(|c| Ser::constant(mk(c)));
            let mut inc = GnIncremental::new(&sys);
            let eps_solved = if n >= 1 { e.min(n - 1) } else { e };
            for tot in 1..=(s + e) {
                let eps = eps_solved.min(tot);
                if tot > s + eps {
                    continue;
                }
                let at = tr.computing(tot, eps);
                let (want_g, _, _, _) = gn_evaluate_vn(&sys, &sx, at).unwrap();
                let got_g = inc.evaluate_g(&sx, at).unwrap();
                for i in 0..=s.min(tot) {
                    let kk = tot - i;
                    if kk <= eps {
                        for q in 0..4 {
                            assert_eq!(got_g[q].at(i, kk), want_g[q].at(i, kk));
                        }
                    }
                }
                for i in 0..=s.min(tot) {
                    let kk = tot - i;
                    if kk > e || (n >= 1 && kk >= n) {
                        continue;
                    }
                    for xc in &mut sx {
                        xc.set(i, kk, mk(0.15 * next()));
                    }
                }
            }
            let need_top = n >= 1 && n <= e;
            inc.evaluate_final(&sx, tr, need_top).unwrap();
            let (mut got_f, got_v, got_n) = inc.into_fv(tr, need_top);
            if let Some(nrm) = got_n {
                gn_top_jets(n, tr, &nrm, &mut got_f);
            }
            let (_, mut want_f, want_v, want_n) = gn_evaluate_vn(&sys, &sx, tr).unwrap();
            gn_top_jets(n, tr, &want_n, &mut want_f);
            assert_eq!(got_f, want_f);
            assert_eq!(got_v, want_v);
        }
        let tm = |v: f64| {
            crate::blend::fillet_section::feet_tm::Ft::from_points(&[v, 0.01 * v, -0.005 * v])
        };
        for (s, e, n) in [(4, 0, 0), (3, 2, 2), (2, 3, 3)] {
            for r in [[0.5, 0.75], [8.0, 12.0]] {
                run(|v| v, s, e, n, r);
                run(Ivl::from, s, e, n, r);
                run(tm, s, e, n, r);
            }
        }
    }

    /// The memo gives what `Nurbs::of` gives, the second read of a surface from the memo,
    /// and an edit of a copy that shares the NURB's cell leaves the original's data as it is.
    #[test]
    fn the_nurbs_memo_gives_the_surfaces_own_data_and_follows_an_edit() {
        let k = Kernel::default();
        let mut cyl = crate::surface::cone::Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            10.0,
            0.0,
            360.0,
            20.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let s = Surface::from(cyl);
        let bs = as_b_spline(&k, &s).unwrap().unwrap();
        let fresh = Nurbs::of(&bs).unwrap();
        let first = NurbsMemo::of(&k, &bs).unwrap();
        let again = NurbsMemo::of(&k, &bs).unwrap();
        assert_eq!(*first, fresh);
        assert!(
            Arc::ptr_eq(&first, &again),
            "the second read was not the memo's"
        );
        // a copy sharing the cell, edited: the edit detaches, the original reads as before
        let mut edited = bs.clone().into_owned();
        edited.nurb.detach();
        assert!(!edited.nurb.is_cell(&bs.nurb.cell()));
        assert_eq!(*NurbsMemo::of(&k, &bs).unwrap(), fresh);
        // a plane's NURB, made once and kept on it, is read from the memo too
        let p = plane(Vec3::X, Vec3::Y);
        let pb = as_b_spline(&k, &p).unwrap().unwrap();
        let a = NurbsMemo::of(&k, &pb).unwrap();
        let pb = as_b_spline(&k, &p).unwrap().unwrap();
        let b = NurbsMemo::of(&k, &pb).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(*a, Nurbs::of(&pb).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
