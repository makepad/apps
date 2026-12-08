
    use super::*;

    /// A constant `N . d` (degree 0) with twins `t`, `te`.
    fn net(x: f64, t: f64, te: f64) -> Net {
        let c = |v| Bernstein2::new(0, 0, vec![v]).unwrap();
        Net {
            v: c(x),
            t: c(t),
            te: c(te),
        }
    }

    /// A coefficient or bound that is not finite decides nothing, strict or not
    /// (#17724 review: `!above(-x, e)` held for a NaN `x` or an infinite `e`, and
    /// `(te - t).max(0.0)` turned an overflowed `inf - inf` into `0`).
    #[test]
    fn a_coefficient_or_bound_not_finite_proves_nothing() {
        for strict in [true, false] {
            for f in [
                net(f64::NAN, 1.0, 1.0),
                net(1.0, 1.0, f64::INFINITY),
                net(f64::INFINITY, f64::INFINITY, f64::INFINITY),
                net(1.0, f64::NAN, 1.0),
            ] {
                assert_eq!(verdict(&f, 10, strict), Verdict::NotFinite, "{f:?}");
            }
        }
        let overflowed = net(1.0, f64::INFINITY, f64::INFINITY);
        assert!(overflowed.bounds(10).iter().all(|e| e.is_nan()));
        // finite: decided as before
        assert_eq!(verdict(&net(1.0, 1.0, 1.0), 10, true), Verdict::Holds);
        assert_eq!(verdict(&net(-1e-20, 1.0, 1.0), 10, false), Verdict::Holds);
        assert_eq!(verdict(&net(1e-20, 1.0, 1.0), 10, true), Verdict::Precision);
        assert_eq!(verdict(&net(-1.0, 1.0, 1.0), 10, true), Verdict::Fails);
        assert_eq!(verdict(&net(-1.0, 1.0, 1.0), 10, false), Verdict::Fails);
    }

    /// The normals of the NURBS net `rows` (homogeneous points), degrees `p`, `q`.
    fn normals(rows: Vec<Vec<CPoint>>, p: usize, q: usize, uk: &[f64], vk: &[f64]) -> NetNormals {
        let nurb = NlSurface::new(rows, p, q, uk.to_vec(), vk.to_vec()).unwrap();
        NetNormals::of(&nurb, 0.0, true).unwrap().unwrap()
    }

    /// `rows` with every homogeneous coordinate times `s` (a non-rational net's points:
    /// the net scaled about the origin).
    fn scaled(rows: &[Vec<CPoint>], s: f64) -> Vec<Vec<CPoint>> {
        rows.iter()
            .map(|row| {
                row.iter()
                    .map(|c| {
                        let w = if c.w == NOW { NOW } else { c.w * s };
                        CPoint::new(c.x * s, c.y * s, c.z * s, w)
                    })
                    .collect()
            })
            .collect()
    }

    /// `2^-e`, exactly.
    fn two_to_minus(e: u64) -> f64 {
        f64::from_bits((1023 - e) << 52)
    }

    /// The paraboloid `z = x^2 + y^2` over `[-a, a]^2`, an exact biquadratic Bezier net
    /// (normal `Du x Dv = (-2 x, -2 y, 1)`).
    fn paraboloid(a: f64) -> Vec<Vec<CPoint>> {
        let xs = [-a, 0.0, a];
        let zs = [a * a, -a * a, a * a];
        xs.iter()
            .zip(zs)
            .map(|(&x, zx)| {
                xs.iter()
                    .zip(zs)
                    .map(|(&y, zy)| CPoint::new(x, y, zx + zy, NOW))
                    .collect()
            })
            .collect()
    }

    /// The paraboloid's normals: from `+z` they turn `0` to `atan(2 a sqrt 2)` (at the
    /// corners), reversed the same from `-z`; from `+x` a quarter turn less to more
    /// `atan(2 a)`. Each interval holds its closed form and is within `0.05` of it; the
    /// sense at the middle is read from an outward normal along `+z` or `-z`, and none from
    /// one square to the net. Scaled to `2^-1000` (its normal's coefficients near `2^-2000`
    /// were it not rescaled) the intervals are the same.
    #[test]
    fn a_paraboloid_s_normal_interval_holds_its_closed_form() {
        let k = Kernel::default();
        let a = 0.25;
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = normals(paraboloid(a), 2, 2, &knots, &knots);
        let tiny = normals(
            scaled(&paraboloid(a), two_to_minus(1000)),
            2,
            2,
            &knots,
            &knots,
        );
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let pi = core::f64::consts::PI;
        let corner = det::atan(2.0 * a * 2.0_f64.sqrt());
        let side = det::atan(2.0 * a);
        for (reversed, d, exact) in [
            (false, Vec3::new(0.0, 0.0, 1.0), [0.0, corner]),
            (true, Vec3::new(0.0, 0.0, -1.0), [0.0, corner]),
            (false, Vec3::new(0.0, 0.0, -1.0), [pi - corner, pi]),
            (
                false,
                Vec3::new(1.0, 0.0, 0.0),
                [0.5 * pi - side, 0.5 * pi + side],
            ),
        ] {
            let got = net.interval(&k, &domain, reversed, d).unwrap().unwrap();
            let [lo, hi] = got;
            assert!(
                (exact[0] - 0.05..=exact[0]).contains(&lo),
                "{d:?}: {got:?} {exact:?}"
            );
            assert!(
                (exact[1]..=exact[1] + 0.05).contains(&hi),
                "{d:?}: {got:?} {exact:?}"
            );
            assert_eq!(tiny.interval(&k, &domain, reversed, d).unwrap(), Some(got));
        }
        let mid = Point2::new(0.5, 0.5);
        let up = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(net.reversed_at(&k, &domain, mid, up).unwrap(), Some(false));
        assert_eq!(
            net.reversed_at(&k, &domain, mid, up * -1.0).unwrap(),
            Some(true)
        );
        let square = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(net.reversed_at(&k, &domain, mid, square).unwrap(), None);
    }

    /// The half cylinder of radius 1 about z: two rational quadratic quarter arcs, `(1, 0)`
    /// to `(-1, 0)`, extruded 1 along z (normal radial, outward).
    fn half_cylinder() -> Vec<Vec<CPoint>> {
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let row = |x: f64, y: f64, wt: f64| {
            vec![
                CPoint::new(x * wt, y * wt, 0.0, wt),
                CPoint::new(x * wt, y * wt, wt, wt),
            ]
        };
        vec![
            row(1.0, 0.0, 1.0),
            row(1.0, 1.0, w),
            row(0.0, 1.0, 1.0),
            row(-1.0, 1.0, w),
            row(-1.0, 0.0, 1.0),
        ]
    }

    /// The rational branch: over `u` in `[0.25, 0.5]` (45 to 90 degrees) the half cylinder's
    /// normals are `0` to 45 degrees from `+y`; over the whole half (0 to 180 degrees) they
    /// are `0` to pi from `+x`, and the interval is exactly that (#23138 review: the old test
    /// let `None` pass). The same surface in a scaled homogeneous form (#23138, the review
    /// bot: its cross terms' squares underflow unscaled): every coordinate times `2^-600`
    /// gives the same intervals, times `1e-200` (rounded) intervals that still hold the
    /// closed form.
    #[test]
    fn a_rational_cylinder_s_normal_interval_holds_its_closed_form() {
        let k = Kernel::default();
        let pi = core::f64::consts::PI;
        let uk = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        let vk = [0.0, 0.0, 1.0, 1.0];
        let eighth = Extent2d::from_bounds(0.25, 0.0, 0.5, 1.0);
        let half = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let net = normals(half_cylinder(), 2, 1, &uk, &vk);
        let got = net.interval(&k, &eighth, false, y).unwrap().unwrap();
        let exact = core::f64::consts::FRAC_PI_4;
        assert!(
            got[0] == 0.0 && (exact..=exact + 0.05).contains(&got[1]),
            "{got:?}"
        );
        assert_eq!(net.interval(&k, &half, false, x).unwrap(), Some([0.0, pi]));
        let exact_scale = normals(scaled(&half_cylinder(), two_to_minus(600)), 2, 1, &uk, &vk);
        assert_eq!(
            exact_scale.interval(&k, &eighth, false, y).unwrap(),
            Some(got)
        );
        let rounded = normals(scaled(&half_cylinder(), 1e-200), 2, 1, &uk, &vk);
        let near = rounded.interval(&k, &eighth, false, y).unwrap().unwrap();
        assert!(
            near[0] == 0.0 && (exact..=exact + 0.05).contains(&near[1]),
            "{near:?}"
        );
        assert_eq!(
            rounded.interval(&k, &half, false, x).unwrap(),
            Some([0.0, pi])
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
