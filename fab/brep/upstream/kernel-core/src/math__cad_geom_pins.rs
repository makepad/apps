
    use super::*;

    /// The bits of `x`, every NaN alike: Rust promises no NaN's sign or payload (LLVM may swap
    /// the operands of `+` and `*`), so equal results are equal values with NaN as one value.
    trait Canon {
        fn canon(self) -> u64;
    }

    impl Canon for f64 {
        // Not inlined, and the value behind a black box: what is compared is the value the code
        // under test returned, never one the optimiser reasons about across the call.
        #[inline(never)]
        fn canon(self) -> u64 {
            let x = std::hint::black_box(self);
            if x.is_nan() {
                u64::MAX
            } else {
                x.to_bits()
            }
        }
    }

    /// The kernel's code before it called cad-geom, verbatim on its own types.
    mod before {
        use super::{Point3, Transform, Vec3};
        use crate::math::det;

        pub fn triple_product(a: Vec3, b: Vec3, c: Vec3) -> f64 {
            a.x * ((b.y * c.z) - (b.z * c.y))
                + a.y * ((b.z * c.x) - (b.x * c.z))
                + a.z * ((b.x * c.y) - (b.y * c.x))
        }

        pub fn linear_determinant(t: &Transform) -> f64 {
            triple_product(t.x_axis(), t.y_axis(), t.z_axis())
        }

        pub fn concat(a: &Transform, next: &Transform) -> Transform {
            let mut r = [[0.0; 4]; 4];
            for (r_row, a_row) in r.iter_mut().zip(a.m.iter()) {
                for (a_val, b_row) in a_row.iter().zip(next.m.iter()) {
                    for (r_val, b_val) in r_row.iter_mut().zip(b_row.iter()) {
                        *r_val += a_val * b_val;
                    }
                }
            }
            Transform { m: r }
        }

        pub fn transform_point(t: &Transform, p: Point3) -> Point3 {
            let (tx, ty, tz, td) = (t.x_axis(), t.y_axis(), t.z_axis(), t.translation_part());
            Vec3::new(
                td.x + p.x * tx.x + p.y * ty.x + p.z * tz.x,
                td.y + p.x * tx.y + p.y * ty.y + p.z * tz.y,
                td.z + p.x * tx.z + p.y * ty.z + p.z * tz.z,
            )
        }

        pub fn translation_between(from: Point3, to: Point3) -> Option<Transform> {
            let displacement = to - from;
            if !displacement.to_array().into_iter().all(f64::is_finite) {
                return None;
            }
            Some(Transform::translation(displacement))
        }

        pub fn distance_along(p: Vec3, origin: Vec3, direction: Vec3) -> f64 {
            (p - origin).dot(direction)
        }

        fn finite(v: &[f64]) -> bool {
            v.iter().all(|x| x.is_finite())
        }

        /// `sm_sqrt` before it called cad-geom.
        pub fn sm_sqrt(x: f64) -> f64 {
            if x <= 0.0 {
                0.0
            } else {
                det::sqrt(x)
            }
        }

        pub fn length_squared(v: Vec3) -> f64 {
            (v.x * v.x) + (v.y * v.y) + (v.z * v.z)
        }

        pub fn max_dimension(v: Vec3) -> f64 {
            let mut d = if v.x.abs() > v.y.abs() {
                v.x.abs()
            } else {
                v.y.abs()
            };
            if v.z.abs() > d {
                d = v.z.abs();
            }
            d
        }

        pub fn cross(a: Vec3, o: Vec3) -> Vec3 {
            Vec3::new(
                (a.y * o.z) - (a.z * o.y),
                (a.z * o.x) - (a.x * o.z),
                (a.x * o.y) - (a.y * o.x),
            )
        }

        fn unitize_nonzero(v: Vec3, len_sq: f64) -> Vec3 {
            if (len_sq - 1.0).abs() > 1.0e-24 {
                let len = sm_sqrt(len_sq);
                Vec3::new(v.x / len, v.y / len, v.z / len)
            } else {
                v
            }
        }

        pub fn unitize(v: Vec3) -> Option<Vec3> {
            let len_sq = length_squared(v);
            if len_sq < 1.0e-24 {
                return None;
            }
            Some(unitize_nonzero(v, len_sq))
        }

        pub fn length_and_unit(v: Vec3) -> Option<(f64, Vec3)> {
            let finite = v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
            let scale = max_dimension(v);
            if !(finite && scale > 0.0) {
                return None;
            }
            let scaled = v / scale;
            let len_sq = length_squared(scaled);
            Some((scale * sm_sqrt(len_sq), unitize_nonzero(scaled, len_sq)))
        }

        fn about(fixed: Point3, x: Vec3, y: Vec3, z: Vec3) -> Transform {
            let image = x * fixed.x + y * fixed.y + z * fixed.z;
            Transform::from_axes(x, y, z, fixed - image)
        }

        fn finite3(v: Vec3) -> bool {
            v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
        }

        /// `Err(true)` for numbers not finite, `Err(false)` for an axis of no length.
        pub fn rotation(point: Point3, axis: Vec3, angle: f64) -> Result<Transform, bool> {
            if !(finite3(point) && finite3(axis) && angle.is_finite()) {
                return Err(true);
            }
            let k = unitize(axis).ok_or(false)?;
            let (s, c) = det::sin_cos(angle);
            let v = 1.0 - c;
            let (x, y, z) = (k.x, k.y, k.z);
            Ok(about(
                point,
                Vec3::new(c + x * x * v, x * y * v + z * s, x * z * v - y * s),
                Vec3::new(x * y * v - z * s, c + y * y * v, y * z * v + x * s),
                Vec3::new(x * z * v + y * s, y * z * v - x * s, c + z * z * v),
            ))
        }

        pub fn frame_axes(d: Vec3, v: Vec3) -> Option<[Vec3; 2]> {
            if !(finite3(d) && finite3(v)) {
                return None;
            }
            let (_, d) = length_and_unit(d)?;
            let (_, v) = length_and_unit(v)?;
            let (square, y) = length_and_unit(v - d * v.dot(d))?;
            if square <= 16.0 * f64::EPSILON {
                return None;
            }
            let (_, x) = length_and_unit(cross(y, d))?;
            Some([x, cross(d, x)])
        }

        /// solidcore-ops' `then` before it called cad-geom.
        pub fn then(first: &[[f64; 4]; 4], second: &[[f64; 4]; 4]) -> Option<[[f64; 4]; 4]> {
            if !finite(first.as_flattened()) || !finite(second.as_flattened()) {
                return None;
            }
            let both = concat(&Transform { m: *first }, &Transform { m: *second }).m;
            finite(both.as_flattened()).then_some(both)
        }

        /// solidcore-ops' `translation` before it called cad-geom.
        pub fn translation(by: [f64; 3]) -> Option<[[f64; 4]; 4]> {
            finite(&by).then(|| Transform::translation(Vec3::new(by[0], by[1], by[2])).m)
        }

        /// solidcore-ops' `translated_point` before it called cad-geom.
        pub fn translated_point(point: [f64; 3], by: [f64; 3]) -> [f64; 3] {
            (Vec3::new(point[0], point[1], point[2]) + Vec3::new(by[0], by[1], by[2])).to_array()
        }
    }

    /// A small deterministic generator (`SplitMix64`).
    struct Gen(u64);

    impl Gen {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        /// A number: mostly ordinary sizes, often an edge case (zeros of both signs, the
        /// smallest and largest doubles, subnormals, infinities, NaN, near-equal pairs' parts).
        fn f(&mut self) -> f64 {
            const EDGE: [f64; 14] = [
                0.0,
                -0.0,
                1.0,
                -1.0,
                1e-300,
                -1e-300,
                5e-324,
                f64::MIN_POSITIVE,
                1e300,
                -1e300,
                f64::MAX,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NAN,
            ];
            let r = self.next();
            match r % 8 {
                0 => EDGE[(r >> 8) as usize % EDGE.len()],
                1 => f64::from_bits(self.next()),
                2 => 1.0 + ((r >> 11) as f64 / (1u64 << 53) as f64) * 1e-12,
                _ => {
                    const SCALE: [f64; 13] = [
                        1e-6, 1e-5, 1e-4, 1e-3, 1e-2, 1e-1, 1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6,
                    ];
                    ((r >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * SCALE[((r >> 3) % 13) as usize]
                }
            }
        }

        fn v(&mut self) -> [f64; 3] {
            [self.f(), self.f(), self.f()]
        }

        /// A map: often a near-rigid one (rows nearly parallel when asked), else random numbers.
        fn m(&mut self) -> [[f64; 4]; 4] {
            let mut m = [[0.0; 4]; 4];
            for row in &mut m {
                *row = [self.f(), self.f(), self.f(), self.f()];
            }
            if self.next() % 3 == 0 {
                // near-parallel axes: the second and third rows a hair off the first
                m[1] = [m[0][0], m[0][1] * (1.0 + 1e-15), m[0][2], 0.0];
                m[2] = [m[0][0] * (1.0 - 1e-15), m[0][1], m[0][2], 0.0];
                m[0][3] = 0.0;
                m[3][3] = 1.0;
            }
            m
        }
    }

    fn bits3(v: [f64; 3]) -> [u64; 3] {
        v.map(Canon::canon)
    }

    fn bits16(m: [[f64; 4]; 4]) -> [[u64; 4]; 4] {
        m.map(|r| r.map(Canon::canon))
    }

    const N: usize = 20_000;

    #[test]
    fn cad_geom_placement_maths_is_bit_identical_to_the_kernels() {
        let mut g = Gen(0x5EED_CAD6);
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        for _ in 0..N {
            let (a, b, c) = (g.v(), g.v(), g.v());
            assert_eq!(
                cad_geom::vector::triple_product(a, b, c).canon(),
                before::triple_product(v(a), v(b), v(c)).canon(),
                "{a:?} {b:?} {c:?}"
            );
            assert_eq!(
                cad_geom::vector::distance_along(a, b, c).canon(),
                before::distance_along(v(a), v(b), v(c)).canon(),
                "{a:?} {b:?} {c:?}"
            );
            assert_eq!(
                bits3(cad_geom::affine::translated_point(a, b)),
                bits3(before::translated_point(a, b))
            );
            assert_eq!(
                cad_geom::affine::translation(a).ok().map(bits16),
                before::translation(a).map(bits16),
                "{a:?}"
            );
            assert_eq!(
                cad_geom::affine::translation_between(a, b).ok().map(bits16),
                before::translation_between(v(a), v(b)).map(|t| bits16(t.m)),
                "{a:?} {b:?}"
            );
            let (m, n) = (g.m(), g.m());
            let (tm, tn) = (Transform { m }, Transform { m: n });
            assert_eq!(
                cad_geom::affine::linear_determinant(&m).canon(),
                before::linear_determinant(&tm).canon(),
                "{m:?}"
            );
            assert_eq!(
                bits16(cad_geom::affine::concat(&m, &n)),
                bits16(before::concat(&tm, &tn).m),
                "{m:?} {n:?}"
            );
            assert_eq!(
                cad_geom::affine::then(&m, &n).ok().map(bits16),
                before::then(&m, &n).map(bits16),
                "{m:?} {n:?}"
            );
            assert_eq!(
                bits3(cad_geom::affine::apply_point(&m, a)),
                bits3(before::transform_point(&tm, v(a)).to_array()),
                "{m:?} {a:?}"
            );
            // The kernel's own entry points, now over cad-geom, answer as before too.
            assert_eq!(
                tm.linear_determinant().canon(),
                before::linear_determinant(&tm).canon()
            );
            assert_eq!(bits16(tm.concat(&tn).m), bits16(before::concat(&tm, &tn).m));
            assert_eq!(
                bits3(tm.transform_point(v(a)).to_array()),
                bits3(before::transform_point(&tm, v(a)).to_array())
            );
            assert_eq!(
                v(a).triple_product(v(b), v(c)).canon(),
                before::triple_product(v(a), v(b), v(c)).canon()
            );
            assert_eq!(
                v(a).distance_along(v(b), v(c)).canon(),
                before::distance_along(v(a), v(b), v(c)).canon()
            );
            assert_eq!(
                Transform::translation_between(v(a), v(b))
                    .ok()
                    .map(|t| bits16(t.m)),
                before::translation_between(v(a), v(b)).map(|t| bits16(t.m))
            );
        }
    }

    /// Slice 2: lengths, units, cross products, turns and frames, against the kernel's code.
    #[test]
    fn cad_geom_units_turns_and_frames_are_bit_identical_to_the_kernels() {
        let mut g = Gen(0x00F4_A3E5);
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let opt3 = |o: Option<Vec3>| o.map(|p| bits3(p.to_array()));
        for _ in 0..N {
            let (a, b, c) = (g.v(), g.v(), g.v());
            // near-parallel pairs, for frames
            let b = if g.next() % 4 == 0 {
                [a[0] * (1.0 + 1e-15), a[1], a[2] * (1.0 - 1e-15)]
            } else {
                b
            };
            let x = g.f();
            assert_eq!(
                cad_geom::vector::non_negative_sqrt(x).canon(),
                before::sm_sqrt(x).canon(),
                "{x}"
            );
            assert_eq!(
                crate::geom::vector3d::sqrt(x).canon(),
                before::sm_sqrt(x).canon(),
                "{x}"
            );
            assert_eq!(
                cad_geom::vector::length_squared(a).canon(),
                before::length_squared(v(a)).canon()
            );
            assert_eq!(
                cad_geom::vector::max_dimension(a).canon(),
                before::max_dimension(v(a)).canon()
            );
            assert_eq!(
                bits3(cad_geom::vector::cross(a, b)),
                bits3(before::cross(v(a), v(b)).to_array())
            );
            assert_eq!(
                bits3(v(a).cross(v(b)).to_array()),
                bits3(before::cross(v(a), v(b)).to_array())
            );
            assert_eq!(
                cad_geom::vector::unit(a).map(bits3),
                opt3(before::unitize(v(a))),
                "{a:?}"
            );
            assert_eq!(
                v(a).unitize().ok().map(|p| bits3(p.to_array())),
                opt3(before::unitize(v(a))),
                "{a:?}"
            );
            let lu = |o: Option<(f64, Vec3)>| o.map(|(l, p)| (l.canon(), bits3(p.to_array())));
            assert_eq!(
                cad_geom::vector::length_and_unit(a).map(|(l, p)| (l.canon(), bits3(p))),
                lu(before::length_and_unit(v(a))),
                "{a:?}"
            );
            assert_eq!(
                lu(v(a).length_and_unit()),
                lu(before::length_and_unit(v(a))),
                "{a:?}"
            );
            assert_eq!(
                cad_geom::affine::directed_unit(a).map(bits3),
                before::length_and_unit(v(a)).map(|(_, p)| bits3(p.to_array()))
            );
            let angle = g.f();
            let old = before::rotation(v(c), v(a), angle);
            let new = cad_geom::affine::rotation(c, a, angle);
            match (&new, &old) {
                (Ok(m), Ok(t)) => assert_eq!(bits16(*m), bits16(t.m), "{c:?} {a:?} {angle}"),
                (Err(cad_geom::affine::TurnRefused::NotFinite), Err(true))
                | (Err(cad_geom::affine::TurnRefused::NoAxis), Err(false)) => {}
                _ => panic!("{c:?} {a:?} {angle}: {new:?} vs {old:?}"),
            }
            assert_eq!(
                Transform::rotation(v(c), v(a), angle)
                    .ok()
                    .map(|t| bits16(t.m)),
                old.ok().map(|t| bits16(t.m))
            );
            let fa =
                |o: Option<[Vec3; 2]>| o.map(|[p, q]| [bits3(p.to_array()), bits3(q.to_array())]);
            assert_eq!(
                cad_geom::affine::frame_axes(a, b).map(|[p, q]| [bits3(p), bits3(q)]),
                fa(before::frame_axes(v(a), v(b))),
                "{a:?} {b:?}"
            );
            assert_eq!(
                fa(Transform::frame_axes(v(a), v(b))),
                fa(before::frame_axes(v(a), v(b))),
                "{a:?} {b:?}"
            );
        }
    }

    /// Slice 3's kernel code from before it called cad-geom, verbatim.
    #[allow(clippy::all, clippy::pedantic)]
    mod before3 {
        use crate::math::finite3;
        use crate::math::{Point3, Vec3};

        pub fn diff_products_sign(a1: f64, b1: f64, a2: f64, b2: f64) -> Option<i32> {
            fn product_key(a: f64, b: f64) -> (i32, (i32, u128)) {
                let (sa, ea) = significand_exponent(a);
                let (sb, eb) = significand_exponent(b);
                let product = u128::from(sa) * u128::from(sb);
                if product == 0 {
                    return (0, (0, 0));
                }
                let sign = if a.is_sign_negative() == b.is_sign_negative() {
                    1
                } else {
                    -1
                };
                // Nonzero u128 has 0..=127 leading zeros, so the shift cannot overflow.
                let shift = product.leading_zeros();
                (sign, (ea + eb + 127 - shift as i32, product << shift))
            }

            if ![a1, b1, a2, b2].into_iter().all(f64::is_finite) {
                return None;
            }

            let (s1, p1) = product_key(a1, b1);
            let (s2, p2) = product_key(a2, b2);
            Some(match s1.cmp(&s2) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Greater => 1,
                std::cmp::Ordering::Equal => match p1.cmp(&p2) {
                    std::cmp::Ordering::Less => -s1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => s1,
                },
            })
        }

        pub fn significand_exponent(value: f64) -> (u64, i32) {
            let bits = value.to_bits();
            let fraction = bits & ((1_u64 << 52) - 1);
            let exponent = ((bits >> 52) & 0x7ff) as i32;
            if exponent == 0 {
                (fraction, -1074)
            } else {
                (fraction | (1_u64 << 52), exponent - 1075)
            }
        }

        struct RectangleFrame {
            edge: [f64; 2],
            cursor: [f64; 2],
            normal: [f64; 2],
            length: f64,
            height: f64,
        }

        fn rectangle_frame(a: [f64; 2], b: [f64; 2], h: [f64; 2]) -> Option<RectangleFrame> {
            if !a.iter().chain(&b).chain(&h).all(|v| v.is_finite()) {
                return None;
            }
            let ([ax, ay], [bx, by], [hx, hy]) = (a, b, h);
            let (dx, dy, vx, vy) = (bx - ax, by - ay, hx - ax, hy - ay);
            let length = crate::math::det::hypot(dx, dy);
            if !(length.is_finite() && length > 0.0 && vx.is_finite() && vy.is_finite()) {
                return None;
            }
            let (nx, ny) = (-dy / length, dx / length);
            let height = nx * vx + ny * vy;
            height.is_finite().then_some(RectangleFrame {
                edge: [dx, dy],
                cursor: [vx, vy],
                normal: [nx, ny],
                length,
                height,
            })
        }

        pub fn plane_onto_line(
            origin: Point3,
            x: Vec3,
            y: Vec3,
            at: Point3,
            dir: Vec3,
        ) -> Option<(Point3, Vec3, Vec3)> {
            if ![origin, x, y, at, dir].into_iter().all(finite3) {
                return None;
            }
            let n = x.cross(y);
            let along = n - dir * dir.dot(n);
            if along.length() <= 1e-6 {
                return None;
            }
            let to = along.unitize().ok()?;
            let k = n.cross(to);
            let (sin, cos) = (k.length(), n.dot(to));
            let (x, y) = match k.unitize() {
                Ok(k) if sin > 1e-12 => {
                    let tilt = |v: Vec3| v * cos + k.cross(v) * sin + k * (k.dot(v) * (1.0 - cos));
                    (tilt(x), tilt(y))
                }
                _ => (x, y),
            };
            Some((origin - to * to.dot(origin - at), x, y))
        }

        pub fn rect_of_aspect(
            bl: Point3,
            br: Point3,
            top_left: Option<Point3>,
            normal: Vec3,
            aspect: f64,
        ) -> Option<[Point3; 4]> {
            let along = br - bl;
            let up = match top_left {
                Some(tl) => tl - bl,
                None => normal.cross(along) * aspect,
            };
            let (width, height) = (along.length(), up.length());
            let ok = width > 1e-9
                && height > 1e-9
                && width.is_finite()
                && height.is_finite()
                && along.cross(up).length() > 1e-6 * width * height;
            if !ok {
                return None;
            }
            Some([bl, br, br + up, bl + up])
        }

        pub fn rectangle_corner(
            [ax, ay]: [f64; 2],
            [hx, hy]: [f64; 2],
            centered: bool,
            square: bool,
            width: Option<f64>,
            height: Option<f64>,
        ) -> Option<[f64; 2]> {
            if ![ax, ay, hx, hy].iter().all(|v| v.is_finite())
                || !width
                    .into_iter()
                    .chain(height)
                    .all(|v| v.is_finite() && v > 0.0)
            {
                return None;
            }
            let (dx, dy) = (hx - ax, hy - ay);
            if !(dx.is_finite() && dy.is_finite()) {
                return None;
            }
            let scale = if centered { 0.5 } else { 1.0 };
            let (mut x, mut y) = (
                width.map_or_else(|| dx.abs(), |w| w * scale),
                height.map_or_else(|| dy.abs(), |h| h * scale),
            );
            if square && !(width.is_some() && height.is_some()) {
                let side = width.or(height).map_or_else(|| x.max(y), |s| s * scale);
                (x, y) = (side, side);
            }
            let corner = [
                ax + if dx < 0.0 { -x } else { x },
                ay + if dy < 0.0 { -y } else { y },
            ];
            let [cx, cy] = corner;
            (corner.iter().all(|v| v.is_finite()) && (!square || (cx != ax && cy != ay)))
                .then_some(corner)
        }

        pub fn rectangle_three_point_dimensions(
            a: [f64; 2],
            b: [f64; 2],
            h: [f64; 2],
        ) -> Option<(f64, f64)> {
            rectangle_frame(a, b, h).map(|frame| (frame.length, frame.height))
        }

        pub fn rectangle_three_point(
            a: [f64; 2],
            b: [f64; 2],
            h: [f64; 2],
            square: bool,
        ) -> Option<[[f64; 2]; 4]> {
            let RectangleFrame {
                edge: [dx, dy],
                cursor: [vx, vy],
                normal: [nx, ny],
                height,
                ..
            } = rectangle_frame(a, b, h)?;
            let ([ax, ay], [bx, by]) = (a, b);
            // For a square the unnormalised quarter turn is exact when the base coordinates are exact.
            let (ox, oy) = if square {
                let sign = if diff_products_sign(dx, vy, dy, vx)? < 0 {
                    -1.0
                } else {
                    1.0
                };
                (-dy * sign, dx * sign)
            } else {
                if height == 0.0 {
                    return None;
                }
                (nx * height, ny * height)
            };
            let far_b = [bx + ox, by + oy];
            let far_a = [ax + ox, ay + oy];
            let corners = [a, b, far_b, far_a];
            (corners.iter().flatten().all(|v| v.is_finite())
                && far_b != b
                && far_a != a
                && far_b != far_a)
                .then_some(corners)
        }

        pub fn fit_aspect(bl: Point3, br: Point3, tl: Point3, aspect: f64) -> Option<(f64, bool)> {
            let (along, up) = (br - bl, tl - bl);
            let normal = along.cross(up).unitize().ok()?;
            rect_of_aspect(bl, br, Some(tl), normal, aspect)?;
            let width = along.length();
            let height = width * aspect;
            let own = bl + normal.cross(along) * aspect;
            let stretched = (tl - own).length() > 1e-6 * (1.0 + width.max(height));
            Some((width, stretched))
        }

        pub fn offset_quad(
            corners: [Point3; 4],
            lift: f64,
        ) -> Option<(Vec3, [Point3; 4], [Point3; 4])> {
            if !(corners.iter().all(|p| finite3(*p)) && lift.is_finite()) {
                return None;
            }
            let [bl, br, _, tl] = corners;
            let normal = (br - bl).cross(tl - bl).unitize().ok()?;
            let off = normal * lift;
            Some((normal, corners.map(|p| p + off), corners.map(|p| p - off)))
        }

        pub fn parallelogram_point(corner: Point3, u: Vec3, v: Vec3, s: f64, t: f64) -> Point3 {
            corner + u * s + v * t
        }
    }

    /// Slice 3: rectangles, pinned pictures, decals and planes onto lines, against the kernel's
    /// code; and the exact sign of a difference of products.
    #[test]
    fn cad_geom_rectangles_and_planes_are_bit_identical_to_the_kernels() {
        let mut g = Gen(0x0003_CAD6);
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let b3 = |p: [f64; 3]| bits3(p);
        let b2 = |p: [f64; 2]| p.map(Canon::canon);
        for _ in 0..N {
            let (a, b, c, d, e) = (g.v(), g.v(), g.v(), g.v(), g.v());
            let (s, t, w) = (g.f(), g.f(), g.f());
            let (p2, q2, r2) = ([a[0], a[1]], [b[0], b[1]], [c[0], c[1]]);
            assert_eq!(
                cad_geom::exact::diff_products_sign(s, t, w, a[0]),
                before3::diff_products_sign(s, t, w, a[0])
            );
            assert_eq!(
                cad_geom::exact::significand_exponent(s),
                before3::significand_exponent(s)
            );
            let flags = g.next();
            let (centered, square) = (flags & 1 == 1, flags & 2 == 2);
            let (wid, hei) = (
                if flags & 4 == 4 { Some(t) } else { None },
                if flags & 8 == 8 { Some(w) } else { None },
            );
            assert_eq!(
                cad_geom::planar::rectangle_corner(p2, q2, centered, square, wid, hei).map(b2),
                before3::rectangle_corner(p2, q2, centered, square, wid, hei).map(b2)
            );
            assert_eq!(
                cad_geom::planar::rectangle_three_point_dimensions(p2, q2, r2)
                    .map(|(l, h)| (l.canon(), h.canon())),
                before3::rectangle_three_point_dimensions(p2, q2, r2)
                    .map(|(l, h)| (l.canon(), h.canon()))
            );
            assert_eq!(
                cad_geom::planar::rectangle_three_point(p2, q2, r2, square).map(|c| c.map(b2)),
                before3::rectangle_three_point(p2, q2, r2, square).map(|c| c.map(b2))
            );
            let tl = if flags & 16 == 16 { Some(c) } else { None };
            assert_eq!(
                cad_geom::affine::rect_of_aspect(a, b, tl, d, s).map(|c| c.map(b3)),
                before3::rect_of_aspect(v(a), v(b), tl.map(v), v(d), s)
                    .map(|c| c.map(|p| b3(p.to_array())))
            );
            assert_eq!(
                cad_geom::affine::fit_aspect(a, b, c, s).map(|(x, y)| (x.canon(), y)),
                before3::fit_aspect(v(a), v(b), v(c), s).map(|(x, y)| (x.canon(), y))
            );
            let quad = [a, b, c, d];
            assert_eq!(
                cad_geom::affine::offset_quad(quad, s).map(|(n, f, k)| (
                    b3(n),
                    f.map(b3),
                    k.map(b3)
                )),
                before3::offset_quad(quad.map(v), s).map(|(n, f, k)| (
                    b3(n.to_array()),
                    f.map(|p| b3(p.to_array())),
                    k.map(|p| b3(p.to_array()))
                ))
            );
            assert_eq!(
                b3(cad_geom::affine::parallelogram_point(a, b, c, s, t)),
                b3(before3::parallelogram_point(v(a), v(b), v(c), s, t).to_array())
            );
            // planes onto lines: unit square axes and a unit direction, often near the normal
            let x = cad_geom::vector::unit(b).unwrap_or([1.0, 0.0, 0.0]);
            let y =
                cad_geom::vector::unit(cad_geom::vector::cross(x, c)).unwrap_or([0.0, 1.0, 0.0]);
            let dir = if flags & 32 == 32 {
                cad_geom::vector::unit([
                    x[1] * y[2] - x[2] * y[1] + 1e-7 * s,
                    x[2] * y[0] - x[0] * y[2],
                    x[0] * y[1] - x[1] * y[0],
                ])
                .unwrap_or(e)
            } else {
                cad_geom::vector::unit(e).unwrap_or(e)
            };
            assert_eq!(
                cad_geom::affine::plane_onto_line(a, x, y, d, dir).map(|(o, p, q)| (
                    b3(o),
                    b3(p),
                    b3(q)
                )),
                before3::plane_onto_line(v(a), v(x), v(y), v(d), v(dir)).map(|(o, p, q)| (
                    b3(o.to_array()),
                    b3(p.to_array()),
                    b3(q.to_array())
                ))
            );
            // and the kernel's entry points, now over cad-geom
            assert_eq!(
                rectangle_three_point(p2, q2, r2, square).map(|c| c.map(b2)),
                before3::rectangle_three_point(p2, q2, r2, square).map(|c| c.map(b2))
            );
            assert_eq!(
                plane_onto_line(v(a), v(x), v(y), v(d), v(dir)).map(|(o, p, q)| (
                    b3(o.to_array()),
                    b3(p.to_array()),
                    b3(q.to_array())
                )),
                before3::plane_onto_line(v(a), v(x), v(y), v(d), v(dir)).map(|(o, p, q)| (
                    b3(o.to_array()),
                    b3(p.to_array()),
                    b3(q.to_array())
                ))
            );
        }
    }

    /// Slice 4's kernel code from before it called cad-geom, verbatim.
    mod before4 {
        use crate::math::Vec3;

        pub fn canonical_axis_direction(v: Vec3) -> Vec3 {
            let s = v;
            let coordinates = s.to_array();
            let largest = coordinates
                .iter()
                .fold(0.0_f64, |size, coordinate| size.max(coordinate.abs()));
            match coordinates
                .iter()
                .find(|coordinate| coordinate.abs() >= largest * (1.0 - 1e-9))
            {
                Some(coordinate) if *coordinate < 0.0 => -s,
                _ => s,
            }
        }

        pub fn unit_axis_direction(s: Vec3, min_length: f64) -> Option<Vec3> {
            let length = s.length();
            (length > min_length && length.is_finite())
                .then(|| canonical_axis_direction(s / length))
        }

        pub fn axis_squared_frame(x: Vec3, y: Vec3, noise: f64) -> Option<[Vec3; 2]> {
            if !(crate::math::finite3(x)
                && crate::math::finite3(y)
                && noise.is_finite()
                && noise >= 0.0)
            {
                return None;
            }
            let clean = |v: Vec3| {
                let c = |a: f64| if a.abs() < noise { 0.0 } else { a };
                Vec3::new(c(v.x), c(v.y), c(v.z)).unitize().ok()
            };
            let (x, y) = (clean(x)?, clean(y)?);
            x.cross(y).unitize().ok()?;
            Some([x, y])
        }
    }

    /// Slice 4: an axis's canonical sense, unit axis directions and axis-squared plane axes.
    #[test]
    fn cad_geom_axis_directions_are_bit_identical_to_the_kernels() {
        let mut g = Gen(0x0004_CAD6);
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let b3 = |p: [f64; 3]| bits3(p);
        for _ in 0..N {
            let (a, b) = (g.v(), g.v());
            // ties for the largest coordinate, and axes a hair off the world axes
            let a = match g.next() % 4 {
                0 => [a[0], -a[0], a[2]],
                1 => [1.0, 1e-13 * a[1], -1e-14 * a[2]],
                _ => a,
            };
            let (min, noise) = (g.f(), g.f().abs() * 1e-6);
            assert_eq!(
                b3(cad_geom::affine::canonical_axis_direction(a)),
                b3(before4::canonical_axis_direction(v(a)).to_array())
            );
            assert_eq!(
                b3(v(a).canonical_axis_direction().to_array()),
                b3(before4::canonical_axis_direction(v(a)).to_array())
            );
            assert_eq!(
                cad_geom::affine::unit_axis_direction(a, min).map(b3),
                before4::unit_axis_direction(v(a), min).map(|p| b3(p.to_array()))
            );
            assert_eq!(
                v(a).unit_axis_direction(min).map(|p| b3(p.to_array())),
                before4::unit_axis_direction(v(a), min).map(|p| b3(p.to_array()))
            );
            let fa = |o: Option<[Vec3; 2]>| o.map(|[p, q]| [b3(p.to_array()), b3(q.to_array())]);
            assert_eq!(
                cad_geom::affine::axis_squared_axes(a, b, noise).map(|[p, q]| [b3(p), b3(q)]),
                fa(before4::axis_squared_frame(v(a), v(b), noise))
            );
            assert_eq!(
                fa(Transform::axis_squared_frame(v(a), v(b), noise)),
                fa(before4::axis_squared_frame(v(a), v(b), noise))
            );
        }
    }

    /// Slice 5's kernel code from before it called cad-geom, verbatim on free functions.
    mod before5 {
        use crate::math::{det, Vec3, EFF_ZERO_SQ, PI};

        /// `Err(true)` for no length, `Err(false)` for no perpendicular.
        pub fn make_unit_ortho_vectors(
            v: Vec3,
            y_reference: Option<Vec3>,
        ) -> Result<[Vec3; 3], bool> {
            let x_axis = v.unitize().map_err(|_| true)?;
            if let Some(y_ref) = y_reference {
                let z_axis = x_axis.cross(y_ref);
                let len_sq = z_axis.length_squared();
                if len_sq > EFF_ZERO_SQ {
                    let z_axis = z_axis.unitize_or_z();
                    let y_axis = z_axis.cross(x_axis).unitize_or_z();
                    return Ok([x_axis, y_axis, z_axis]);
                }
            }
            let mut z_axis = x_axis.cross(Vec3::new(0.0, 1.0, 0.0));
            let len_sq = z_axis.length_squared();
            if len_sq < EFF_ZERO_SQ {
                z_axis = x_axis.cross(Vec3::new(0.0, 0.0, 1.0));
                if z_axis.length_squared() < EFF_ZERO_SQ {
                    return Err(false);
                }
            }
            let z_axis = z_axis.unitize_or_z();
            let y_axis = z_axis.cross(x_axis).unitize_or_z();
            Ok([x_axis, y_axis, z_axis])
        }

        pub fn signed_unit_angle(n: Vec3, start: Vec3, end: Vec3) -> Option<f64> {
            if ![n, start, end]
                .iter()
                .all(|v| (v.length_squared() - 1.0).abs() <= 1e-9)
                || n.dot(start).abs() > 1e-9
                || n.dot(end).abs() > 1e-9
            {
                return None;
            }
            let sin = n.dot(start.cross(end));
            let cos = start.dot(end).clamp(-1.0, 1.0);
            Some(if cos < 0.0 && sin.abs() < 1e-12 {
                PI
            } else {
                det::atan2(sin, cos)
            })
        }
    }

    /// Slice 5: orthonormal frames and signed angles between unit directions.
    #[test]
    fn cad_geom_frames_and_signed_angles_are_bit_identical_to_the_kernels() {
        let mut g = Gen(0x0005_CAD6);
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let b3 = |p: [f64; 3]| bits3(p);
        let fr = |r: Result<[Vec3; 3], bool>| r.map(|f| f.map(|p| b3(p.to_array())));
        for _ in 0..N {
            let (a, b) = (g.v(), g.v());
            // references along the vector, and vectors along the y axis
            let a = if g.next() % 5 == 0 {
                [1e-9 * a[0], a[1], 0.0]
            } else {
                a
            };
            let y_ref = match g.next() % 3 {
                0 => None,
                1 => Some([a[0] * 2.0, a[1] * 2.0, a[2] * 2.0]),
                _ => Some(b),
            };
            let new = cad_geom::vector::unit_ortho_vectors(a, y_ref)
                .map(|f| f.map(b3))
                .map_err(|e| e == cad_geom::vector::OrthoRefused::NoLength);
            assert_eq!(
                new,
                fr(before5::make_unit_ortho_vectors(v(a), y_ref.map(v))),
                "{a:?} {y_ref:?}"
            );
            assert_eq!(
                v(a).make_unit_ortho_vectors(y_ref.map(v))
                    .ok()
                    .map(|f| f.map(|p| b3(p.to_array()))),
                before5::make_unit_ortho_vectors(v(a), y_ref.map(v))
                    .ok()
                    .map(|f| f.map(|p| b3(p.to_array())))
            );
            // unit directions square to a unit normal, from random frames
            if let Ok([n, s, _]) = cad_geom::vector::unit_ortho_vectors(a, Some(b)) {
                let t = g.f();
                let (sn, cs) = (det::sin(t), det::cos(t));
                let e = cad_geom::vector::unit_or_z([s[0] * cs, s[1] * cs, s[2] * cs]);
                for (start, end) in [
                    (s, e),
                    (s, [-s[0], -s[1], -s[2]]),
                    (s, s),
                    (n, s),
                    (s, [s[0] * sn, s[1], s[2]]),
                ] {
                    assert_eq!(
                        cad_geom::vector::signed_unit_angle(n, start, end).map(Canon::canon),
                        before5::signed_unit_angle(v(n), v(start), v(end)).map(Canon::canon),
                        "{n:?} {start:?} {end:?}"
                    );
                    assert_eq!(
                        v(n).signed_unit_angle(v(start), v(end))
                            .ok()
                            .map(Canon::canon),
                        before5::signed_unit_angle(v(n), v(start), v(end)).map(Canon::canon)
                    );
                }
            }
        }
    }

    /// Slice 6's kernel code from before it called cad-geom, verbatim on free functions.
    mod before6 {
        use crate::geom::tol;
        use crate::math::{det, Vec3, EFF_ZERO_SQ, PI};

        fn sqrt(x: f64) -> f64 {
            if x <= 0.0 {
                0.0
            } else {
                det::sqrt(x)
            }
        }

        pub fn acos(x: f64) -> f64 {
            if x >= 1.0 {
                return 0.0;
            }
            if x <= -1.0 {
                return PI;
            }
            det::acos(x)
        }

        pub fn asin(x: f64) -> f64 {
            if x >= 1.0 {
                return PI / 2.0;
            }
            if x <= -1.0 {
                return -PI / 2.0;
            }
            det::asin(x)
        }

        pub fn angle_between(a: Vec3, o: Vec3) -> Option<f64> {
            let v1_len_sq = a.length_squared();
            let v2_len_sq = o.length_squared();
            if tol::is_zero_squared(v1_len_sq) || tol::is_zero_squared(v2_len_sq) {
                return None;
            }
            let dot_prep = a.dot(o);
            let dot_sign = if dot_prep < 0.0 { -1.0 } else { 1.0 };
            let dot_squared = (dot_prep * dot_prep) / v1_len_sq / v2_len_sq;
            let dot = dot_sign * sqrt(dot_squared);
            if dot_squared < 0.81 {
                Some(acos(dot))
            } else {
                let crs = a.cross(o);
                let crs_norm = crs.length_squared();
                let mag = sqrt(crs_norm / v1_len_sq / v2_len_sq);
                Some(if dot < 0.0 { PI - asin(mag) } else { asin(mag) })
            }
        }

        pub fn parallel_sense(a: Vec3, o: Vec3, ang_tol_deg: f64) -> (bool, Option<bool>) {
            let mut parallel = false;
            let mut anti = None;
            if a.length_squared() > EFF_ZERO_SQ && o.length_squared() > EFF_ZERO_SQ {
                let mut ang = angle_between(a, o).unwrap_or(0.0);
                if ang > PI / 2.0 {
                    ang = PI - ang;
                    anti = Some(true);
                } else {
                    anti = Some(false);
                }
                if ang < ang_tol_deg * (PI / 180.0) {
                    parallel = true;
                }
            }
            (parallel, anti)
        }

        pub fn with_sense_of(v: Vec3, like: Vec3) -> Option<Vec3> {
            let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
            if !finite(v) || !finite(like) {
                return None;
            }
            if v.length_squared() <= EFF_ZERO_SQ || like.length_squared() <= EFF_ZERO_SQ {
                return None;
            }
            let scaled = |v: Vec3| v * (1.0 / v.x.abs().max(v.y.abs()).max(v.z.abs()));
            let anti = parallel_sense(scaled(v), scaled(like), 0.0).1?;
            Some(if anti { -v } else { v })
        }
    }

    /// Slice 6: angles between vectors and their sense, with the kernel's tolerance passed in.
    #[test]
    fn cad_geom_angles_and_senses_are_bit_identical_to_the_kernels() {
        let mut g = Gen(0x0006_CAD6);
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let zero_sq = crate::geom::tol::scaled_zero_sq();
        for _ in 0..N {
            let (a, b) = (g.v(), g.v());
            // near parallel and near antiparallel pairs, and tiny vectors
            let b = match g.next() % 5 {
                0 => [a[0] * (1.0 + 1e-12), a[1], -a[2] * 1e-13 + a[2]],
                1 => [-a[0], -a[1] * (1.0 - 1e-12), -a[2]],
                2 => [b[0] * 1e-13, b[1] * 1e-13, b[2] * 1e-13],
                _ => b,
            };
            let x = g.f();
            assert_eq!(
                cad_geom::vector::clamped_acos(x).canon(),
                before6::acos(x).canon(),
                "{x}"
            );
            assert_eq!(
                cad_geom::vector::clamped_asin(x).canon(),
                before6::asin(x).canon(),
                "{x}"
            );
            assert_eq!(
                cad_geom::vector::angle_between(a, b, zero_sq).map(Canon::canon),
                before6::angle_between(v(a), v(b)).map(Canon::canon),
                "{a:?} {b:?}"
            );
            assert_eq!(
                v(a).angle_between(v(b)).ok().map(Canon::canon),
                before6::angle_between(v(a), v(b)).map(Canon::canon)
            );
            let tol_deg = g.f().abs() % 10.0;
            assert_eq!(
                cad_geom::vector::parallel_sense(a, b, tol_deg, zero_sq),
                before6::parallel_sense(v(a), v(b), tol_deg),
                "{a:?} {b:?} {tol_deg}"
            );
            assert_eq!(
                v(a).parallel_sense(v(b), tol_deg),
                before6::parallel_sense(v(a), v(b), tol_deg)
            );
            assert_eq!(
                cad_geom::vector::with_sense_of(a, b, zero_sq).map(bits3),
                before6::with_sense_of(v(a), v(b)).map(|p| bits3(p.to_array())),
                "{a:?} {b:?}"
            );
            assert_eq!(
                v(a).with_sense_of(v(b)).map(|p| bits3(p.to_array())),
                before6::with_sense_of(v(a), v(b)).map(|p| bits3(p.to_array()))
            );
        }
    }

    /// The clamped arc functions at and one ulp either side of ±1, at ±0, and at NaN and the
    /// infinities: the old clamps and NaN behaviour exactly.
    #[test]
    fn clamped_arc_functions_keep_their_edges() {
        let up = |x: f64| f64::from_bits(x.to_bits() + 1);
        let down = |x: f64| f64::from_bits(x.to_bits() - 1);
        let edges = [
            1.0,
            up(1.0),
            down(1.0),
            -1.0,
            up(-1.0),
            down(-1.0),
            0.0,
            -0.0,
            f64::NAN,
            -f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for x in edges {
            assert_eq!(
                cad_geom::vector::clamped_acos(x).canon(),
                before6::acos(x).canon(),
                "{x}"
            );
            assert_eq!(
                cad_geom::vector::clamped_asin(x).canon(),
                before6::asin(x).canon(),
                "{x}"
            );
            assert_eq!(
                crate::geom::vector3d::acos(x).canon(),
                before6::acos(x).canon(),
                "{x}"
            );
            assert_eq!(
                crate::geom::vector3d::asin(x).canon(),
                before6::asin(x).canon(),
                "{x}"
            );
        }
        // NaN stays NaN; past ±1 the clamps answer exactly (a negative's bits grow with its size,
        // so `up(-1.0)` is one ulp below -1)
        assert!(cad_geom::vector::clamped_acos(f64::NAN).is_nan());
        assert!(cad_geom::vector::clamped_asin(f64::NAN).is_nan());
        assert_eq!(cad_geom::vector::clamped_acos(up(1.0)), 0.0);
        assert_eq!(cad_geom::vector::clamped_acos(up(-1.0)), PI);
        assert_eq!(cad_geom::vector::clamped_asin(up(1.0)), PI / 2.0);
        assert_eq!(cad_geom::vector::clamped_asin(up(-1.0)), -PI / 2.0);
    }

    /// cad-geom's refusal reads as the kernel interface's refusal of the same input did.
    #[test]
    fn a_refusal_reads_invalid_argument() {
        assert_eq!(cad_geom::Refused.to_string(), "invalid argument");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
