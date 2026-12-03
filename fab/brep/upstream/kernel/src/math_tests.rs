
    use super::*;

    #[test]
    fn translation_between_brings_the_first_point_to_the_second() {
        let from = Vec3::new(4.0, 5.0, -10.0);
        let to = Vec3::new(5.0, -1.0, 20.0);
        let translation = Transform::translation_between(from, to).unwrap();
        let mut points = [from.to_array()];
        translation.transform_points(&mut points);
        assert_eq!(points, [to.to_array()]);
        assert!(
            Transform::translation_between(Vec3::ZERO, Vec3::new(f64::INFINITY, 0.0, 0.0)).is_err()
        );
    }

    #[test]
    fn transform_face_turn_composition_respects_world_order_and_winding() {
        let (axis, angle) = compose_turn(Vec3::X, HALF_PI, Vec3::Y, HALF_PI).unwrap();
        let combined = Transform::rotation(Point3::ZERO, axis, angle).unwrap();
        // X takes Y to Z, then Y takes Z to X. Reversing the two turns gives Z.
        assert!((combined.transform_vector(Vec3::Y) - Vec3::X).length() < 1e-10);
        assert_eq!(
            compose_turn(Vec3::Z, TWO_PI, -Vec3::Z, HALF_PI),
            Some((Vec3::Z, TWO_PI - HALF_PI))
        );
        assert_eq!(compose_turn(Vec3::X, 0.0, Vec3::ZERO, HALF_PI), None);
    }

    /// Rounding below `noise` along a world axis is dropped and the axes come back unit; a plane
    /// tilted for real, and one with nothing to drop, keep their axes; parallel, empty or
    /// non-finite axes and a bad `noise` give `None`.
    #[test]
    fn an_axis_squared_frame_drops_only_the_rounding() {
        let tilted = Transform::axis_squared_frame(
            Vec3::new(1.0, 2e-15, 0.0),
            Vec3::new(-3e-16, 1.0, 1e-15),
            1e-12,
        );
        assert_eq!(tilted, Some([Vec3::X, Vec3::Y]));
        let (s, c) = (det::sin(0.3_f64), det::cos(0.3_f64));
        let real = [Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0)];
        assert_eq!(
            Transform::axis_squared_frame(real[0], real[1], 1e-12),
            Some(real)
        );
        assert_eq!(
            Transform::axis_squared_frame(Vec3::X, Vec3::new(1.0, 1e-15, 0.0), 1e-12),
            None,
            "parallel once cleaned"
        );
        assert_eq!(
            Transform::axis_squared_frame(Vec3::new(1e-13, 0.0, 0.0), Vec3::Y, 1e-12),
            None,
            "no length once cleaned"
        );
        assert_eq!(
            Transform::axis_squared_frame(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::Y, 1e-12),
            None
        );
        for noise in [-1.0, f64::INFINITY, f64::NAN] {
            assert_eq!(Transform::axis_squared_frame(Vec3::X, Vec3::Y, noise), None);
        }
    }

    #[test]
    fn rigid_maps_include_reflections_but_reject_scale_shear_and_hostile_entries() {
        let rigid = |m: Transform| m.is_rigid(1e-6, 1e-12);
        assert!(rigid(Transform::IDENTITY));
        assert!(rigid(Transform::translation(Vec3::new(3.0, -4.0, 5.0))));
        assert!(rigid(
            Transform::rotation(Point3::ZERO, Vec3::Z, 0.7).unwrap()
        ));
        assert!(rigid(Transform::reflection(Point3::ZERO, Vec3::X).unwrap()));
        for (row, col, value) in [
            (0, 0, 2.0),
            (1, 0, 0.01),
            (0, 3, 1e-6),
            (3, 3, 0.0),
            (3, 0, f64::INFINITY),
            (2, 1, f64::NAN),
        ] {
            let mut m = Transform::IDENTITY;
            m.m[row][col] = value;
            assert!(!rigid(m), "{row} {col} {value}");
        }
        assert!(!Transform::IDENTITY.is_rigid(f64::NAN, 1e-12));
        assert!(!Transform::IDENTITY.is_rigid(1e-6, 0.0));
    }

    #[test]
    fn plane_motion_uses_the_plane_origin_and_axes_and_rejects_tilts_and_reflections() {
        // Plane normal X, with local axes Y and Z, away from the world origin.
        // A quarter turn about X maps (10, 20, 30) to (10, -30, 20).
        let origin = Point3::new(10.0, 20.0, 30.0);
        let motion = |m: Transform| m.plane_motion(origin, Vec3::Y, Vec3::Z, 1e-9, 1e-12);
        let turn = Transform::from_axes(Vec3::X, Vec3::Z, -Vec3::Y, Vec3::ZERO);
        let (a, b) = motion(turn).unwrap();
        assert_eq!(a, [[0.0, -1.0], [1.0, 0.0]]);
        assert_eq!(b, Vec2::new(-50.0, -10.0));
        assert!(motion(Transform::IDENTITY).is_none());
        assert!(motion(Transform::rotation(Point3::ZERO, Vec3::Y, 0.2).unwrap()).is_none());
        assert!(motion(Transform::reflection(Point3::ZERO, Vec3::Y).unwrap()).is_none());
        // A normal displacement leaves every projected coordinate unchanged.
        let (a, b) = motion(Transform::translation(Vec3::X * 5.0)).unwrap();
        assert_eq!(a, [[1.0, 0.0], [0.0, 1.0]]);
        assert_eq!(b, Vec2::ZERO);
        assert!(motion(Transform::translation(Vec3::new(f64::NAN, 0.0, 0.0))).is_none());
    }

    #[test]
    fn point_arrays_keep_their_order_under_an_affine_map() {
        let map = Transform {
            m: [
                [2.0, 0.0, 0.0, 0.0],
                [1.0, -1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [10.0, 20.0, 30.0, 1.0],
            ],
        };
        let mut points = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]];
        map.transform_points(&mut points);
        assert_eq!(points, [[14.0, 18.0, 33.0], [23.0, 15.0, 36.0]]);
        map.transform_points(&mut []);
    }

    #[test]
    fn transformed_box_holds_its_moved_corners_and_an_empty_box_stays_empty() {
        // A quarter turn about z, then a move by (10, 20, 30): x goes to y, y to -x.
        let map = Transform {
            m: [
                [0.0, 1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [10.0, 20.0, 30.0, 1.0],
            ],
        };
        let (lo, hi) = map.transformed_box(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 2.0, 3.0));
        let (want_lo, want_hi) = (Point3::new(8.0, 20.0, 30.0), Point3::new(10.0, 21.0, 33.0));
        for (got, want, out) in [
            (lo.x, want_lo.x, -1.0),
            (lo.y, want_lo.y, -1.0),
            (lo.z, want_lo.z, -1.0),
            (hi.x, want_hi.x, 1.0),
            (hi.y, want_hi.y, 1.0),
            (hi.z, want_hi.z, 1.0),
        ] {
            // outside the exact image, by no more than its rounding
            assert!((got - want) * out > 0.0 && (got - want).abs() < 1e-13);
        }
        let empty = (Point3::new(1.0, 0.0, 0.0), Point3::new(0.0, 1.0, 1.0));
        assert_eq!(map.transformed_box(empty.0, empty.1), empty);
        // 1 + 2^-53 rounds to 1: the box still holds it.
        let tiny = det::powi(2f64, -53);
        let shift = Transform::translation(Vec3::new(1.0, 0.0, 0.0));
        let p = Point3::new(tiny, 0.0, 0.0);
        let (lo, hi) = shift.transformed_box(p, p);
        assert!(lo.x < 1.0 && hi.x > 1.0 && hi.x - lo.x < 1e-14);
    }

    #[test]
    fn repeated_rigid_turns_keep_plane_axes_square_and_keep_uv_scales() {
        use crate::nurbs::math::gamma;
        let tilt = Transform::rotation(Point3::ZERO, Vec3::X, 1.5e-6).unwrap();
        let turn = Transform::rotation(Point3::ZERO, Vec3::Z, 1_f64.to_radians()).unwrap();
        let [mut u, mut v] = tilt.rigid_plane_axes(Vec3::X * 2.0, Vec3::Y * 3.0).unwrap();
        for _ in 0..360 {
            [u, v] = turn.rigid_plane_axes(u, v).unwrap();
            assert!(u.dot(v).abs() <= gamma(3) * u.length() * v.length());
            assert!((u.length() - 2.0).abs() < 1e-12);
            assert!((v.length() - 3.0).abs() < 1e-12);
        }
    }

    #[test]
    fn a_rigid_turn_preserves_a_skew_plane_parametrisation() {
        let turn =
            Transform::rotation(Point3::ZERO, Vec3::Z, core::f64::consts::FRAC_PI_2).unwrap();
        let [u, v] = turn
            .rigid_plane_axes(Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 3.0, 0.0))
            .unwrap();
        assert!((u - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-14);
        assert!((v - Vec3::new(-3.0, 1.0, 0.0)).length() < 1e-14);
        assert!((u.dot(v) - 2.0).abs() < 1e-14);
    }

    /// The largest difference between two matrices' entries.
    fn apart(a: &Transform, b: &Transform) -> f64 {
        a.m.iter()
            .flatten()
            .zip(b.m.iter().flatten())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_quarter_turn_about_z_takes_x_to_y_and_keeps_its_line() {
        use crate::geom::certified::Verdict;
        let q = core::f64::consts::FRAC_PI_2;
        let turn = Transform::rotation(Point3::ZERO, Vec3::new(0.0, 0.0, 2.0), q).unwrap();
        let want = Transform::from_axes(Vec3::Y, -Vec3::X, Vec3::Z, Point3::ZERO);
        assert!(apart(&turn, &want) <= 1e-15, "{turn:?}");
        // about the line through (10, 0, 0) along z: that point stays, (11, 0, 0) goes to
        // (10, 1, 0)
        let p = Point3::new(10.0, 0.0, 0.0);
        let turn = Transform::rotation(p, Vec3::Z, q).unwrap();
        assert!(turn.transform_point(p).distance(p) <= 1e-14);
        let image = turn.transform_point(Point3::new(11.0, 0.0, 0.0));
        assert!(
            image.distance(Point3::new(10.0, 1.0, 0.0)) <= 1e-14,
            "{image:?}"
        );
        // a turn about a skew axis keeps lengths and its axis
        let axis = Vec3::new(1.0, 2.0, 2.0);
        let turn = Transform::rotation(p, axis, 0.7).unwrap();
        assert!(
            turn.transform_point(p + axis * 3.0)
                .distance(p + axis * 3.0)
                <= 1e-12
        );
        for r in turn.row_lengths() {
            assert!((r - 1.0).abs() <= 1e-14);
        }
        assert_eq!(turn.is_regular(1e-9), Verdict::Yes);
    }

    #[test]
    fn a_scale_keeps_its_centre_and_a_mirror_twice_is_the_identity() {
        let c = Point3::new(1.0, -2.0, 3.0);
        let scale = Transform::uniform_scaling(c, 2.5).unwrap();
        assert!(scale.transform_point(c).distance(c) <= 1e-14);
        let p = scale.transform_point(c + Vec3::X);
        assert!(p.distance(c + Vec3::X * 2.5) <= 1e-14, "{p:?}");
        // the mirror in y = 5, an axis normal of any length: every entry exact
        let mirror =
            Transform::reflection(Point3::new(7.0, 5.0, -1.0), Vec3::new(0.0, 3.0, 0.0)).unwrap();
        assert_eq!(
            mirror.transform_point(Point3::new(1.0, 2.0, 3.0)),
            Point3::new(1.0, 8.0, 3.0)
        );
        assert_eq!(mirror.concat(&mirror), Transform::IDENTITY);
        // a slanted mirror keeps its plane's points and reverses its normal
        let n = Vec3::new(1.0, 1.0, 0.0);
        let mirror = Transform::reflection(c, n).unwrap();
        assert!(mirror.transform_point(c).distance(c) <= 1e-14);
        let back = mirror.transform_point(c + n);
        assert!(back.distance(c - n) <= 1e-14, "{back:?}");
    }

    #[test]
    fn a_map_after_its_inverse_is_the_identity_and_a_singular_one_has_none() {
        // a turn about a line off the origin, then a move and a scale
        let turn = Transform::rotation(Point3::new(1.0, 2.0, 3.0), Vec3::new(1.0, -2.0, 2.0), 0.7)
            .unwrap();
        let map = turn
            .concat(&Transform::translation(Vec3::new(4.0, -5.0, 6.0)))
            .concat(&Transform::uniform_scaling(Point3::new(-1.0, 0.5, 2.0), 2.5).unwrap());
        let inv = map.inverse().unwrap();
        let size = map.m.iter().flatten().fold(1.0_f64, |a, x| a.max(x.abs()));
        for (p, q) in [(map, inv), (inv, map)] {
            let back = p.concat(&q);
            assert!(
                apart(&back, &Transform::IDENTITY) <= 1e-15 * size,
                "{back:?}"
            );
        }
        // a mirror in a plane square to an axis is its own inverse, exactly
        let mirror = Transform::reflection(Point3::new(7.0, 5.0, -1.0), Vec3::Y).unwrap();
        assert_eq!(mirror.inverse().unwrap(), mirror);
        // a flattening and a projective map have none
        let mut flat = Transform::IDENTITY;
        flat.m[2] = [0.0; 4];
        let mut projective = Transform::IDENTITY;
        projective.m[0][3] = 1.0;
        for m in [flat, projective] {
            assert!(matches!(
                m.inverse(),
                Err(crate::error::SolidError::InvalidInput { operation, .. }) if operation == OP_MAPS
            ));
        }
    }

    #[test]
    fn maps_from_numbers_refuse_what_is_not_finite_or_has_no_size() {
        let bad = |r: crate::error::Result<Transform>| matches!(r, Err(crate::error::SolidError::InvalidInput { operation, .. }) if operation == OP_MAPS);
        assert!(bad(Transform::rotation(Point3::ZERO, Vec3::ZERO, 1.0)));
        assert!(bad(Transform::rotation(Point3::ZERO, Vec3::Z, f64::NAN)));
        assert!(bad(Transform::rotation(
            Point3::new(f64::INFINITY, 0.0, 0.0),
            Vec3::Z,
            1.0
        )));
        assert!(bad(Transform::uniform_scaling(Point3::ZERO, 0.0)));
        assert!(bad(Transform::uniform_scaling(Point3::ZERO, f64::NAN)));
        assert!(bad(Transform::reflection(Point3::ZERO, Vec3::ZERO)));
        assert!(bad(Transform::reflection(
            Point3::ZERO,
            Vec3::new(f64::NAN, 1.0, 0.0)
        )));
        assert!(bad(Transform::into_plane_frame(
            Point3::ZERO,
            Vec3::ZERO,
            Vec3::Y
        )));
        assert!(bad(Transform::into_plane_frame(
            Point3::ZERO,
            Vec3::X,
            Vec3::new(-3.0, 0.0, 0.0)
        )));
        assert!(bad(Transform::into_plane_frame(
            Point3::new(f64::NAN, 0.0, 0.0),
            Vec3::X,
            Vec3::Y
        )));
    }

    /// Into a plane's frame: the plane's origin goes to the origin, a point along its x axis
    /// to X, along its normal to Z (its level above the plane), and the map is rigid. The
    /// plane through (3, 4, 5) with x = 2Z and y = (1, -1, 0) has the unit normal
    /// x̂ × ŷ = (1, 1, 0)/√2; a skew `y` in that plane gives the same frame.
    #[test]
    fn into_a_planes_frame_its_normal_is_z() {
        let o = Point3::new(3.0, 4.0, 5.0);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let n = Vec3::new(s, s, 0.0);
        let skew = Vec3::new(1.0, -1.0, 7.0);
        for y in [Vec3::new(1.0, -1.0, 0.0), skew] {
            let t = Transform::into_plane_frame(o, Vec3::new(0.0, 0.0, 2.0), y).unwrap();
            let near = |a: Point3, b: Point3| (a - b).length() < 1e-12;
            assert!(near(t.transform_point(o), Point3::ZERO));
            assert!(near(
                t.transform_point(o + Vec3::Z * 2.5),
                Point3::new(2.5, 0.0, 0.0)
            ));
            assert!(near(
                t.transform_point(o + n * 4.0),
                Point3::new(0.0, 0.0, 4.0)
            ));
            assert!(near(
                t.transform_point(o + Vec3::new(s, -s, 0.0)),
                Point3::new(0.0, 1.0, 0.0)
            ));
            assert!(t.is_regular(0.0).is_yes());
        }
    }

    /// Onto a line: the top plane brought onto a line 30° above it through (1, 2, 3) along
    /// (0, cos 30°, sin 30°) tilts 30° about X (its x axis stays) and holds the line; onto a
    /// line it lies parallel to it only moves; a line square to it, or within
    /// [`PLANE_ONTO_LINE_SQUARE_SIN`] of square, and numbers not finite are refused.
    #[test]
    fn a_plane_brought_onto_a_line_tilts_the_least_and_holds_it() {
        let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-12;
        let (c, s) = (det::cos(30f64.to_radians()), det::sin(30f64.to_radians()));
        let (at, dir) = (Point3::new(1.0, 2.0, 3.0), Vec3::new(0.0, c, s));
        let (o, x, y) = plane_onto_line(Point3::ZERO, Vec3::X, Vec3::Y, at, dir).unwrap();
        let n = x.cross(y);
        assert!(near(x, Vec3::X), "{x:?}");
        assert!(near(y, dir), "{y:?}");
        assert!((n.dot(Vec3::Z) - c).abs() < 1e-12 && n.dot(dir).abs() < 1e-12);
        assert!((at - o).dot(n).abs() < 1e-12 && (at + dir * 7.0 - o).dot(n).abs() < 1e-12);

        let (o, x, y) = plane_onto_line(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Point3::new(0.0, 3.0, 2.0),
            Vec3::X,
        )
        .unwrap();
        assert_eq!((x, y), (Vec3::X, Vec3::Y));
        assert!(near(o, Point3::new(0.0, 0.0, 2.0)), "{o:?}");

        let tilt = 1e-8;
        let steep = Vec3::new(0.0, tilt, (1.0 - tilt * tilt).sqrt());
        for dir in [Vec3::Z, -Vec3::Z, steep] {
            assert_eq!(
                plane_onto_line(Point3::ZERO, Vec3::X, Vec3::Y, at, dir),
                None
            );
        }
        assert_eq!(
            plane_onto_line(
                Point3::new(f64::NAN, 0.0, 0.0),
                Vec3::X,
                Vec3::Y,
                at,
                Vec3::X
            ),
            None
        );
    }

    #[test]
    fn a_rigid_motion_is_regular_and_a_flattening_is_not() {
        use crate::geom::certified::Verdict;
        let turn = Transform::from_axes(
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(-0.8, 0.6, 0.0),
            Vec3::Z,
            Vec3::new(1.0, 2.0, 3.0),
        );
        assert_eq!(turn.is_regular(1e-9), Verdict::Yes);
        // Scaled by 2, 3, 4: conditioning 0.5; the lower bound proves 24 / sqrt(29 * 244)
        // = 0.285, the rows' lengths cap it at 2 / 4.
        let stretch = Transform::from_axes(
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(0.0, 0.0, 4.0),
            Vec3::ZERO,
        );
        assert_eq!(stretch.is_regular(0.28), Verdict::Yes);
        assert_eq!(stretch.is_regular(0.29), Verdict::Undecided);
        assert_eq!(stretch.is_regular(0.5), Verdict::Undecided);
        assert_eq!(stretch.is_regular(0.51), Verdict::No);
        // The identity's bound is 1 / 3 exactly: not proved above it.
        assert_eq!(
            Transform::IDENTITY.is_regular(1.0 / 3.0),
            Verdict::Undecided
        );
        // Every product of its determinant is exactly 0: proved singular.
        let flat = Transform::from_axes(Vec3::X, Vec3::Y, Vec3::new(1.0, 1.0, 0.0), Vec3::ZERO);
        assert_eq!(flat.is_regular(0.0), Verdict::No);
        assert_eq!(flat.is_regular(1e-9), Verdict::No);
        // Nearly flat: a determinant of 1e-300 rounds relatively, so it is proved non-zero.
        let thin = Transform::from_axes(Vec3::X, Vec3::Y, Vec3::new(0.3, 0.7, 1e-300), Vec3::ZERO);
        assert_eq!(thin.is_regular(0.0), Verdict::Yes);
        let mut nan = Transform::IDENTITY;
        nan.m[3][0] = f64::NAN;
        assert_eq!(nan.is_regular(0.0), Verdict::No);
        let mut projective = Transform::IDENTITY;
        projective.m[0][3] = 1.0;
        assert_eq!(projective.is_regular(0.0), Verdict::No);
        let mut zero_row = Transform::IDENTITY;
        zero_row.m[1] = [0.0; 4];
        assert_eq!(zero_row.is_regular(0.0), Verdict::No);
    }

    /// A map that flattens one direction against the others is not regular however its
    /// determinant compares with its rows' lengths (each row's scale apart, `(1e-300, 1, 1)`
    /// was proved regular); one that flattens by less than the ratio is.
    #[test]
    fn a_flattening_against_the_other_directions_is_refused() {
        use crate::geom::certified::Verdict;
        let diag = |a: f64, b: f64, c: f64| {
            Transform::from_axes(
                Vec3::new(a, 0.0, 0.0),
                Vec3::new(0.0, b, 0.0),
                Vec3::new(0.0, 0.0, c),
                Vec3::ZERO,
            )
        };
        assert_eq!(diag(1e-300, 1.0, 1.0).is_regular(1e-9), Verdict::No);
        assert_eq!(diag(1.0, 1e-10, 1.0).is_regular(1e-9), Verdict::No);
        assert_eq!(diag(1.0, 1.0, 1e-5).is_regular(1e-9), Verdict::Yes);
        // A row spanning more than 2^1022: the scaling flushes its small entry and the other
        // rows' products underflow; never a wrong answer (conditioning about 1e-300).
        let wide =
            Transform::from_axes(Vec3::new(1e300, 1e-300, 0.0), Vec3::Y, Vec3::Z, Vec3::ZERO);
        assert_eq!(wide.is_regular(1e-9), Verdict::No);
        assert_ne!(wide.is_regular(0.0), Verdict::No);
    }

    /// A uniform scale is regular however small or large, subnormal included: its
    /// conditioning is 1, which no underflow or overflow of the products may hide (a
    /// subnormal scale was `Undecided`: its row scale overflowed).
    #[test]
    fn a_tiny_or_huge_uniform_scale_is_regular() {
        for s in [1e-110, 1e110, 1e-300, 1e300, 1e-310, f64::from_bits(1)] {
            let mut m = Transform::IDENTITY;
            for (i, row) in m.m.iter_mut().enumerate().take(3) {
                row[i] = s;
            }
            assert_eq!(
                m.is_regular(1e-9),
                crate::geom::certified::Verdict::Yes,
                "{s}"
            );
        }
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn constants_match_upstream_literals() {
        // Upstream SmMath.h literals round to the std constants bit for bit.
        assert_eq!(PI, 3.1415926535897932384626433832795028841971693993751);
        assert_eq!(HALF_PI, 1.5707963267948965192313216916397514420985846996875);
        assert_eq!(TWO_PI, 6.2831853071795864769252867665590057683943387987502);
    }

    #[test]
    fn dot_cross_length() {
        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(-4.0, 5.0, 0.5);
        assert_eq!(a.dot(b), -4.0 + 10.0 + 1.5);
        assert_eq!(
            a.cross(b),
            Vec3::new(2.0 * 0.5 - 3.0 * 5.0, 3.0 * -4.0 - 0.5, 5.0 + 8.0)
        );
        assert_eq!(Vec3::X.cross(Vec3::Y), Vec3::Z);
        assert_eq!(Vec3::new(3.0, 4.0, 12.0).length(), 13.0);
        assert_eq!(a.cross(b).dot(a), 0.0);
    }

    #[test]
    fn transform_point_vector_concat() {
        let rot_z = Transform::from_axes(Vec3::Y, -Vec3::X, Vec3::Z, Vec3::ZERO);
        let tr = Transform::translation(Vec3::new(1.0, 2.0, 3.0));
        let p = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(rot_z.transform_point(p), Vec3::new(0.0, 1.0, 0.0));
        // concat applies self first, then the argument.
        let both = rot_z.concat(&tr);
        assert_eq!(both.transform_point(p), Vec3::new(1.0, 3.0, 3.0));
        assert_eq!(both.transform_vector(p), Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(Transform::IDENTITY.concat(&both), both);
        assert_eq!(Transform::default(), Transform::IDENTITY);
    }

    #[test]
    fn pivot_displacement_makes_a_turn_about_the_origin_a_turn_about_the_pivot() {
        let rot_z = Transform::from_axes(Vec3::Y, -Vec3::X, Vec3::Z, Vec3::ZERO);
        let pivot = Vec3::new(0.0, 10.0, 0.0);
        let d = rot_z.pivot_displacement(pivot);
        assert_eq!(d, Vec3::new(10.0, 10.0, 0.0));
        // The pivot stays where it is under the turn followed by the displacement.
        assert_eq!(rot_z.transform_vector(pivot) + d, pivot);
        // No turn, no displacement; a translation in the map is not read as a turn.
        assert_eq!(Transform::IDENTITY.pivot_displacement(pivot), Vec3::ZERO);
        let tr = Transform::translation(Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(tr.pivot_displacement(pivot), Vec3::ZERO);
    }

    #[test]
    fn centroid_and_mean_radius_uses_the_arithmetic_mean_radius() {
        let points = [
            Point2::new(0.0, 0.0),
            Point2::new(6.0, 0.0),
            Point2::new(0.0, 6.0),
        ];
        let summary = centroid_and_mean_radius(&points).unwrap();
        assert_eq!(summary.centroid, Point2::new(2.0, 2.0));
        let expected = (2.0 * 2.0_f64.sqrt() + 4.0 * 5.0_f64.sqrt()) / 3.0;
        assert!((summary.mean_distance - expected).abs() <= 2.0 * f64::EPSILON * expected);
        assert_ne!(
            summary.mean_distance, 4.0,
            "the RMS radius is not the mean radius"
        );

        let moved = [
            Point2::new(0.0, 0.0),
            Point2::new(6.0, 0.0),
            Point2::new(0.0, 12.0),
        ];
        let moved_summary = centroid_and_mean_radius(&moved).unwrap();
        assert_eq!(moved_summary.centroid, Point2::new(2.0, 4.0));
        let moved_expected =
            (2.0 * 5.0_f64.sqrt() + 4.0 * 2.0_f64.sqrt() + 2.0 * 17.0_f64.sqrt()) / 3.0;
        assert!(
            (moved_summary.mean_distance - moved_expected).abs()
                <= 2.0 * f64::EPSILON * moved_expected
        );
    }

    #[test]
    fn centroid_and_mean_radius_accepts_single_and_duplicate_points() {
        let one = Point2::new(3.0, -4.0);
        assert_eq!(
            centroid_and_mean_radius(&[one]).unwrap(),
            PointSetSummary {
                centroid: one,
                mean_distance: 0.0,
            }
        );
        assert_eq!(
            centroid_and_mean_radius(&[one, one, one]).unwrap(),
            PointSetSummary {
                centroid: one,
                mean_distance: 0.0,
            }
        );
    }

    #[test]
    fn centroid_and_mean_radius_refuses_empty_non_finite_and_overflowing_sets() {
        assert!(centroid_and_mean_radius(&[]).is_err());
        assert!(centroid_and_mean_radius(&[Point2::new(f64::NAN, 0.0)]).is_err());
        assert!(centroid_and_mean_radius(&[Point2::new(0.0, f64::INFINITY)]).is_err());
        assert!(centroid_and_mean_radius(&[
            Point2::new(f64::MAX, 0.0),
            Point2::new(f64::MAX, 0.0),
        ])
        .is_err());
        assert!(centroid_and_mean_radius(&[
            Point2::new(-f64::MAX, 0.0),
            Point2::new(f64::MAX, 0.0),
        ])
        .is_err());
    }

    /// A piece running along its line has the region on the line's left, one running against it
    /// on its right; a piece off the line, a line or piece with no length and bad numbers give
    /// none.
    #[test]
    fn a_piece_on_a_line_tells_the_side_its_region_is_on() {
        let (p, q) = ([0.0, 1.0], [0.0, 21.0]);
        assert_eq!(
            left_side_along_line_2d([0.0, 5.0], [0.0, 9.0], p, q, 1e-9),
            Some(true)
        );
        assert_eq!(
            left_side_along_line_2d([0.0, 9.0], [0.0, 5.0], p, q, 1e-9),
            Some(false)
        );
        // Past the line's ends, on its carrier, still on it.
        assert_eq!(
            left_side_along_line_2d([0.0, 30.0], [0.0, 25.0], p, q, 1e-9),
            Some(false)
        );
        assert_eq!(
            left_side_along_line_2d([1e-6, 5.0], [0.0, 9.0], p, q, 1e-9),
            None
        );
        assert_eq!(
            left_side_along_line_2d([0.0, 5.0], [0.0, 5.0], p, q, 1e-9),
            None
        );
        assert_eq!(
            left_side_along_line_2d([0.0, 5.0], [0.0, 9.0], p, p, 1e-9),
            None
        );
        assert_eq!(
            left_side_along_line_2d([0.0, 5.0], [0.0, 9.0], p, q, f64::NAN),
            None
        );
        assert_eq!(
            left_side_along_line_2d([f64::NAN, 5.0], [0.0, 9.0], p, q, 1e-9),
            None
        );
        assert_eq!(distance_2d([1.0, 1.0], [4.0, 5.0]), 5.0);
        // A short line far from the origin tells the same side as at the origin.
        for x in [0.0, 5e5] {
            let (p, q) = ([x, 0.0], [x, 4e-4]);
            assert_eq!(
                left_side_along_line_2d([x, 1e-4], [x, 3e-4], p, q, 1e-9),
                Some(true),
                "{x}"
            );
            assert_eq!(
                left_side_along_line_2d([x, 3e-4], [x, 1e-4], p, q, 1e-9),
                Some(false),
                "{x}"
            );
        }
    }

    /// A counter-clockwise arc piece has the region inside its circle, a clockwise one outside;
    /// a piece on another circle, with no sweep or bad numbers gives none.
    #[test]
    fn an_arc_piece_tells_whether_its_region_is_inside_the_circle() {
        let c = [0.0, 19.4];
        assert_eq!(
            left_side_inside_circle_2d(c, 3.04, 1.2, c, 3.04, 1e-9),
            Some(true)
        );
        assert_eq!(
            left_side_inside_circle_2d(c, 3.04, -1.2, c, 3.04, 1e-9),
            Some(false)
        );
        assert_eq!(
            left_side_inside_circle_2d([0.0, 20.0], 3.04, 1.2, c, 3.04, 1e-9),
            None
        );
        assert_eq!(
            left_side_inside_circle_2d(c, 3.05, 1.2, c, 3.04, 1e-9),
            None
        );
        assert_eq!(
            left_side_inside_circle_2d(c, 3.04, 0.0, c, 3.04, 1e-9),
            None
        );
        assert_eq!(
            left_side_inside_circle_2d(c, 3.04, f64::NAN, c, 3.04, 1e-9),
            None
        );
    }

    #[test]
    fn vec2_basics() {
        let a = Vec2::new(3.0, 4.0);
        assert_eq!(a.length(), 5.0);
        assert_eq!((a - a + a * 2.0).dot(-a), -50.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
