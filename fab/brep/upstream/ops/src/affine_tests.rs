
    use super::*;

    /// The calls answered by cad-geom refuse in ops' own words, as they did before.
    #[test]
    fn cad_geom_refusals_read_as_ops_refusals() {
        assert_eq!(cad_geom::Refused.to_string(), Error::Argument.to_string());
        assert_eq!(translation([f64::NAN, 0.0, 0.0]), Err(Error::Argument));
        assert_eq!(
            translation_between([f64::MAX, 0.0, 0.0], [-f64::MAX, 0.0, 0.0]),
            Err(Error::Argument)
        );
        let big = [[f64::MAX; 4]; 4];
        assert_eq!(then(&big, &big), Err(Error::Argument));
    }

    #[test]
    fn direction_cosine_uses_unit_directions() {
        assert_eq!(
            direction_cosine([0.0, 0.0, 2.0], [0.0, 0.0, 3.0]),
            Some(1.0)
        );
        assert_eq!(
            direction_cosine([0.0, 0.0, 2.0], [0.0, 0.0, -1.0]),
            Some(-1.0)
        );
        assert_eq!(direction_cosine([0.0; 3], [1.0, 0.0, 0.0]), None);
        assert_eq!(
            direction_cosine([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
            None
        );
    }

    /// A frame's axes along a direction: `y` keeps the part of `v` square to `d`, `x = y × d`;
    /// a `v` along `d` or a `d` of no length is refused.
    #[test]
    fn frame_axes_take_v_square_to_d_and_cross_them() {
        assert_eq!(
            frame_axes([0.0, 0.0, 2.0], [0.0, 3.0, 5.0]).unwrap(),
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert_eq!(
            frame_axes([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]).unwrap(),
            [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert!(frame_axes([0.0, 0.0, 1.0], [0.0, 0.0, 3.0]).is_err());
        assert!(frame_axes([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).is_err());
    }

    /// brett19's probes on #22066: `v` the unit `d` leaned by `k` ulps along `p` square to it.
    /// Along `d` (and within its rounding) it is refused; from 65 ulps on, at a sine of 5e-7, and
    /// at 1e±300, `x` and `y` are unit and square to `d` and to each other within a few ulps.
    #[test]
    fn frame_axes_are_a_frame_for_any_v_taken_and_refuse_one_along_d() {
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        // d along the unit u, its frame checked against u
        let check = |d: [f64; 3], u: [f64; 3], v: [f64; 3]| {
            let [x, y] = frame_axes(d, v).unwrap();
            for (a, b, want) in [
                (x, x, 1.0),
                (y, y, 1.0),
                (x, y, 0.0),
                (x, u, 0.0),
                (y, u, 0.0),
            ] {
                assert!((dot(a, b) - want).abs() < 8.0 * f64::EPSILON, "{x:?} {y:?}");
            }
            // y along v's part square to d
            assert!(dot(y, v) > 0.0);
        };
        // (2, 3, 6) / 7 and (6, 2, -3) / 7: unit and square to each other
        let d = [2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0];
        let p = [6.0 / 7.0, 2.0 / 7.0, -3.0 / 7.0];
        let leaned = |k: f64| [0, 1, 2].map(|i| d[i] + k * f64::EPSILON * p[i]);
        assert!(frame_axes(d, d).is_err());
        assert!(frame_axes(d, d.map(|c| -2.0 * c)).is_err());
        for k in [65.0, 100.0, 1e3, 1e4, 5e-7 / f64::EPSILON, 1e11, 1e15] {
            check(d, d, leaned(k));
        }
        check([2e300, 3e300, 6e300], d, [1e300, 0.0, 0.0]);
        check([2e-300, 3e-300, 6e-300], d, [0.0, 0.0, 1e-300]);
    }

    /// A face's plane tilted by rounding comes back square to the axes; one tilted for real
    /// keeps its axes; parallel axes give `None`.
    #[test]
    fn plane_axes_tilted_by_rounding_come_back_square() {
        assert_eq!(
            axis_squared_axes([1.0, 0.0, 2e-15], [0.0, 1.0, -1e-15], 1e-12),
            Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]])
        );
        assert_eq!(
            axis_squared_axes([0.6, 0.0, 0.8], [0.0, 1.0, 0.0], 1e-12),
            Some([[0.6, 0.0, 0.8], [0.0, 1.0, 0.0]])
        );
        assert_eq!(
            axis_squared_axes([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1e-12),
            None
        );
    }

    #[test]
    fn projection_motion_undoes_seen_before_applying_now() {
        let seen = translation([3.0, 4.0, 0.0]).unwrap();
        let now = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 0.0, 1.0],
        ];
        let motion = |seen: &Matrix, now: &Matrix| {
            projection_motion(seen, now, [0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        };
        let (a, b) = motion(&seen, &now).unwrap();
        // Old point (3,4) is the source origin. It now projects to (10,20).
        assert_eq!(a, [[0.0, -1.0], [1.0, 0.0]]);
        assert_eq!(b, [14.0, 17.0]);
        assert_eq!(
            [
                a[0][0] * 3.0 + a[0][1] * 4.0 + b[0],
                a[1][0] * 3.0 + a[1][1] * 4.0 + b[1]
            ],
            [10.0, 20.0]
        );
        assert!(motion(&seen, &seen).is_none());
        let mut singular = seen;
        singular[0] = [0.0; 4];
        assert!(motion(&singular, &now).is_none());
        let mut hostile = now;
        hostile[3][1] = f64::INFINITY;
        assert!(motion(&seen, &hostile).is_none());
    }

    #[test]
    fn a_direction_takes_the_sense_of_another_and_none_without_length() {
        assert_eq!(
            same_sense([0.0, -2.0, 0.0], [0.1, 1.0, 0.0]),
            Some([0.0, 2.0, 0.0])
        );
        assert_eq!(
            same_sense([0.0, 2.0, 0.0], [0.1, 1.0, 0.0]),
            Some([0.0, 2.0, 0.0])
        );
        // Not parallel at all: still the sense of the nearer half.
        assert_eq!(
            same_sense([1.0, -1.0, 0.0], [0.0, 1.0, 0.0]),
            Some([-1.0, 1.0, 0.0])
        );
        assert_eq!(same_sense([0.0; 3], [0.0, 1.0, 0.0]), None);
        assert_eq!(same_sense([0.0, 1.0, 0.0], [0.0; 3]), None);
        assert_eq!(same_sense([f64::NAN, 1.0, 0.0], [0.0, 1.0, 0.0]), None);
    }

    #[test]
    fn the_least_turn_between_two_directions_is_about_their_cross_product() {
        let (axis, angle) = turn_between([1.0, 0.0, 0.0], [0.0, 2.0, 0.0]).unwrap();
        assert_eq!(axis, [0.0, 0.0, 1.0]);
        assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-15);
        assert_eq!(
            turn_between([0.0, 3.0, 0.0], [0.0, 1.0, 0.0]),
            Some(([0.0, 0.0, -1.0], 0.0))
        );
        // Opposite off the axes, with rounding noise: a half turn about an axis square to `from`.
        let from = [0.36, 0.48, 0.8];
        let to = [-0.36, -0.48, -0.800_000_000_000_000_2];
        let (axis, angle) = turn_between(from, to).unwrap();
        assert!((angle - std::f64::consts::PI).abs() < 1e-7, "{angle}");
        let along = axis[0] * from[0] + axis[1] * from[1] + axis[2] * from[2];
        let squared = axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2];
        assert!(
            along.abs() < 1e-12 && (squared - 1.0).abs() < 1e-12,
            "{axis:?}"
        );
        assert_eq!(turn_between([0.0; 3], [0.0, 1.0, 0.0]), None);
        assert_eq!(turn_between([0.0, 1.0, 0.0], [f64::NAN, 0.0, 0.0]), None);
    }

    #[test]
    fn signed_unit_angle_keeps_the_axis_order_and_half_turn_direction() {
        let (normal, start, end) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(
            signed_unit_angle(normal, start, end).unwrap(),
            std::f64::consts::FRAC_PI_2
        );
        assert_eq!(
            signed_unit_angle(normal, end, start).unwrap(),
            -std::f64::consts::FRAC_PI_2
        );
        assert_eq!(
            signed_unit_angle(normal, start, [-1.0, -5e-13, 0.0]).unwrap(),
            std::f64::consts::PI
        );
        assert_eq!(
            signed_unit_angle(start, normal, start),
            Err(Error::Refused {
                operation: "geom::vector3d::Vec3::signed_unit_angle",
                reason: "expected unit directions perpendicular to a unit normal",
            })
        );
    }

    /// The mirror in the plane y = 0.
    const MIRROR_Y: Matrix = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    const IDENTITY: Matrix = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    /// `p` under `m`, in the row-vector convention.
    fn apply(m: &Matrix, p: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|j| p[0] * m[0][j] + p[1] * m[1][j] + p[2] * m[2][j] + m[3][j])
    }

    fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
    }

    fn regular(m: &Matrix) -> bool {
        Transform { m: *m }.is_regular(REGULAR_RATIO) == Verdict::Yes
    }

    #[test]
    fn a_box_reaches_its_own_length_along_its_own_axis() {
        let (lo, hi) = ([0.0, 0.0, 0.0], [4.0, 2.0, 1.0]);
        assert_eq!(
            extent_along(lo, hi, &IDENTITY, [1.0, 0.0, 0.0]).unwrap(),
            4.0
        );
        assert_eq!(
            extent_along(lo, hi, &IDENTITY, [0.0, 5.0, 0.0]).unwrap(),
            2.0
        );
        assert!(along_own_axes(&IDENTITY, [0.0, 0.0, -3.0]).unwrap());
        // a move does not change how far it reaches
        let moved = translation([7.0, -3.0, 2.0]).unwrap();
        assert_eq!(extent_along(lo, hi, &moved, [1.0, 0.0, 0.0]).unwrap(), 4.0);
    }

    #[test]
    fn a_turned_box_is_read_along_the_axis_it_has() {
        let (lo, hi) = ([0.0, 0.0, 0.0], [4.0, 2.0, 1.0]);
        // a quarter turn about z takes the body's x to the outer y
        let turn = rotation([0.0; 3], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2).unwrap();
        assert!((extent_along(lo, hi, &turn, [0.0, 1.0, 0.0]).unwrap() - 4.0).abs() < 1e-12);
        assert!((extent_along(lo, hi, &turn, [1.0, 0.0, 0.0]).unwrap() - 2.0).abs() < 1e-12);
        assert!(along_own_axes(&turn, [0.0, 1.0, 0.0]).unwrap());
        // a slanted axis runs along none of the body's axes
        assert!(!along_own_axes(&turn, [1.0, 1.0, 0.0]).unwrap());
        assert!(!along_own_axes(&IDENTITY, [1.0, 1.0, 1.0]).unwrap());
    }

    #[test]
    fn a_zero_not_finite_axis_or_singular_placement_is_refused_by_the_extent_ops() {
        let (lo, hi) = ([0.0; 3], [1.0; 3]);
        let refusal = |e: Error| match e {
            Error::Refused { reason, .. } => reason,
            _ => "other",
        };
        let flat: Matrix = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert_eq!(
            refusal(extent_along(lo, hi, &IDENTITY, [0.0; 3]).unwrap_err()),
            REFUSED_ZERO_AXIS
        );
        assert_eq!(
            refusal(along_own_axes(&IDENTITY, [0.0; 3]).unwrap_err()),
            REFUSED_ZERO_AXIS
        );
        assert_eq!(
            refusal(extent_along(lo, hi, &flat, [1.0, 0.0, 0.0]).unwrap_err()),
            REFUSED_FLAT_MAP
        );
        assert_eq!(
            refusal(along_own_axes(&flat, [1.0, 0.0, 0.0]).unwrap_err()),
            REFUSED_FLAT_MAP
        );
        assert_eq!(
            refusal(extent_along(lo, hi, &IDENTITY, [f64::NAN, 0.0, 1.0]).unwrap_err()),
            REFUSED_NOT_FINITE
        );
        assert_eq!(
            refusal(
                extent_along([f64::NAN, 0.0, 0.0], hi, &IDENTITY, [1.0, 0.0, 0.0]).unwrap_err()
            ),
            REFUSED_NOT_FINITE
        );
        let mut bad = IDENTITY;
        bad[3][0] = f64::INFINITY;
        assert!(along_own_axes(&bad, [1.0, 0.0, 0.0]).is_err());
    }

    #[test]
    fn a_plane_square_to_the_axis_gives_its_offset_and_one_that_is_not_gives_none() {
        let z = [0.0, 0.0, 1.0];
        let at = |m: &Matrix, origin, normal, axis| {
            square_plane_offset(m, origin, normal, axis).unwrap()
        };
        // a face at z = 3 with a normal along z, any length of axis
        assert_eq!(
            at(
                &IDENTITY,
                [1.0, 1.0, 3.0],
                [0.0, 0.0, -2.0],
                [0.0, 0.0, 4.0]
            ),
            Some(3.0)
        );
        // sideways to the axis: not square
        assert_eq!(at(&IDENTITY, [0.0; 3], [1.0, 0.0, 0.0], z), None);
        assert_eq!(at(&IDENTITY, [0.0; 3], [0.0, 1.0, 1.0], z), None);
        // a placement that moves and turns: the face z = 1 of a body turned a quarter about x
        // faces along -y, and the body moved by 5 along y puts it at y = 5 - 1
        let turn = rotation([0.0; 3], [1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2).unwrap();
        let placed = then(&turn, &translation([0.0, 5.0, 0.0]).unwrap()).unwrap();
        let off = at(&placed, [0.0, 0.0, 1.0], z, [0.0, 1.0, 0.0]).unwrap();
        assert!((off - 4.0).abs() < 1e-12);
        assert_eq!(at(&placed, [0.0, 0.0, 1.0], z, [0.0, 0.0, 1.0]), None);
        // no direction to the normal, or not finite: not a face to take
        assert_eq!(at(&IDENTITY, [0.0; 3], [0.0; 3], z), None);
        assert_eq!(at(&IDENTITY, [f64::NAN, 0.0, 0.0], z, z), None);
        // a zero or not finite axis is refused
        assert!(square_plane_offset(&IDENTITY, [0.0; 3], z, [0.0; 3]).is_err());
        assert!(square_plane_offset(&IDENTITY, [0.0; 3], z, [f64::NAN, 0.0, 1.0]).is_err());
    }

    #[test]
    fn a_line_uses_the_frames_inverse_and_only_its_point_is_translated() {
        let frame = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 30.0, 1.0],
        ];
        let origin = [8.0, 21.0, 33.0];
        let direction = [-5.0, 4.0, 6.0];
        assert_eq!(
            line_in_frame(&IDENTITY, origin, direction).unwrap(),
            (origin, direction)
        );
        assert_eq!(
            line_in_frame(&frame, origin, direction).unwrap(),
            ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0])
        );
        assert_eq!(
            line_in_frame(&[[0.0; 4]; 4], origin, direction),
            Err(Error::Argument)
        );
    }

    #[test]
    fn a_placed_axis_is_oriented_in_world_before_entering_the_author_frame() {
        let source = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 30.0, 1.0],
        ];
        let target_inverse = [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [8.0, 21.0, -33.0, 1.0],
        ];
        let point = [1.0, 2.0, 3.0];
        for direction in [[-4.0, 0.0, 0.0], [4.0, 0.0, 0.0]] {
            assert_eq!(
                placed_axis(&source, &target_inverse, point, direction).unwrap(),
                ([0.0; 3], [0.0, -1.0, 0.0])
            );
        }
        assert_eq!(
            placed_axis(&source, &target_inverse, point, [0.0; 3]),
            Err(Error::Argument)
        );
        assert_eq!(
            placed_axis(&source, &target_inverse, [f64::NAN; 3], [1.0; 3]),
            Err(Error::Argument)
        );
    }

    #[test]
    fn a_mirror_in_y_0_is_the_mirror_matrix_and_twice_is_the_identity() {
        assert_eq!(reflection([0.0; 3], [0.0, 1.0, 0.0]).unwrap(), MIRROR_Y);
        // any length of an axis normal, any origin on its plane's side: exact
        for (origin, normal) in [
            ([3.0, 5.0, -2.0], [0.0, 4.0, 0.0]),
            ([1.0, 2.0, 7.5], [0.0, 0.0, -1.0]),
            ([-6.0, 0.0, 1.0], [2.0, 0.0, 0.0]),
        ] {
            let m = reflection(origin, normal).unwrap();
            assert!(regular(&m));
            assert_eq!(then(&m, &m).unwrap(), IDENTITY);
        }
    }

    #[test]
    fn the_displacement_of_a_pivot_is_what_a_turn_about_it_adds() {
        let q = std::f64::consts::FRAC_PI_2;
        let about_origin = rotation([0.0; 3], [0.0, 0.0, 1.0], q).unwrap();
        let pivot = [0.0, 10.0, 0.0];
        let d = pivot_displacement(&about_origin, pivot).unwrap();
        // The turn about the pivot is the turn about the origin, then this move.
        let about_pivot = rotation(pivot, [0.0, 0.0, 1.0], q).unwrap();
        for p in [[1.0, 0.5, 0.5], [-3.0, 2.0, 7.0]] {
            let turned = apply(&about_origin, p);
            assert!(near(
                [turned[0] + d[0], turned[1] + d[1], turned[2] + d[2]],
                apply(&about_pivot, p),
                1e-12
            ));
        }
        assert_eq!(pivot_displacement(&IDENTITY, pivot).unwrap(), [0.0; 3]);
        assert_eq!(
            pivot_displacement(&about_origin, [f64::NAN, 0.0, 0.0]),
            Err(Error::Argument)
        );
    }

    #[test]
    fn transformed_box_holds_the_moved_box_and_refuses_numbers_not_finite() {
        let turn = then(
            &rotation([0.0; 3], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2).unwrap(),
            &translation([10.0, 20.0, 30.0]).unwrap(),
        )
        .unwrap();
        let (lo, hi) = transformed_box(&turn, [0.0; 3], [1.0, 2.0, 3.0]).unwrap();
        assert!(near(lo, [8.0, 20.0, 30.0], 1e-12) && near(hi, [10.0, 21.0, 33.0], 1e-12));
        let empty = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        assert_eq!(transformed_box(&turn, empty.0, empty.1).unwrap(), empty);
        assert!(transformed_box(&turn, [f64::NAN, 0.0, 0.0], [1.0; 3]).is_err());
        // a NaN on one axis is refused even when another axis is reversed (empty)
        assert!(transformed_box(&IDENTITY, [1.0, f64::NAN, 0.0], [0.0, 1.0, 1.0]).is_err());
        assert!(transformed_box(&IDENTITY, [1.0, 0.0, 0.0], [0.0, 1.0, f64::NAN]).is_err());
        let mut bad = IDENTITY;
        bad[3][0] = f64::NAN;
        assert!(transformed_box(&bad, [0.0; 3], [1.0; 3]).is_err());
    }

    #[test]
    fn a_quarter_turn_about_z_takes_x_to_y_and_a_turn_keeps_its_line() {
        let q = std::f64::consts::FRAC_PI_2;
        let m = rotation([0.0; 3], [0.0, 0.0, 1.0], q).unwrap();
        assert!(regular(&m));
        assert!(near(apply(&m, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0], 1e-15));
        assert!(near(apply(&m, [0.0, 1.0, 0.0]), [-1.0, 0.0, 0.0], 1e-15));
        // about the line through (10, 0, 0) along a slanted axis: the line's points stay
        let m = rotation([10.0, 0.0, 0.0], [1.0, 2.0, 2.0], 0.7).unwrap();
        assert!(regular(&m));
        assert!(near(apply(&m, [10.0, 0.0, 0.0]), [10.0, 0.0, 0.0], 1e-13));
        assert!(near(apply(&m, [13.0, 6.0, 6.0]), [13.0, 6.0, 6.0], 1e-12));
    }

    #[test]
    fn a_scale_keeps_its_centre_and_moves_stack() {
        let c = [1.0, -2.0, 3.0];
        let m = scaling(c, 2.5).unwrap();
        assert!(regular(&m));
        assert!(near(apply(&m, c), c, 1e-14));
        assert!(near(apply(&m, [2.0, -2.0, 3.0]), [3.5, -2.0, 3.0], 1e-14));
        let (a, b) = ([1.5, -2.0, 3.0], [0.25, 4.0, -1.0]);
        let sum = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        let stacked = then(&translation(a).unwrap(), &translation(b).unwrap()).unwrap();
        assert_eq!(stacked, translation(sum).unwrap());
        assert!(regular(&stacked));
    }

    #[test]
    fn a_map_then_its_inverse_is_the_identity_and_a_mirror_is_its_own() {
        let turn = rotation([1.0, 2.0, 3.0], [1.0, -2.0, 2.0], 0.7).unwrap();
        let map = then(&turn, &translation([4.0, -5.0, 6.0]).unwrap()).unwrap();
        let size = map.iter().flatten().fold(1.0_f64, |a, x| a.max(x.abs()));
        for m in [
            map,
            then(&map, &scaling([-1.0, 0.5, 2.0], 2.5).unwrap()).unwrap(),
            reflection([0.5, -1.0, 3.0], [1.0, 1.0, 1.0]).unwrap(),
        ] {
            let inv = inverse(&m).unwrap();
            assert!(regular(&inv));
            for back in [then(&m, &inv).unwrap(), then(&inv, &m).unwrap()] {
                let off = back
                    .iter()
                    .flatten()
                    .zip(IDENTITY.iter().flatten())
                    .fold(0.0_f64, |a, (x, y)| a.max((x - y).abs()));
                assert!(off <= 1e-15 * size * 4.0, "{back:?}");
            }
        }
        let mirror = reflection([3.0, 5.0, -2.0], [0.0, 4.0, 0.0]).unwrap();
        assert_eq!(inverse(&mirror).unwrap(), mirror);
        let mut flat = IDENTITY;
        flat[1] = [0.0; 4];
        assert_eq!(inverse(&flat), Err(Error::Argument));
        let mut nan = IDENTITY;
        nan[3][0] = f64::NAN;
        assert_eq!(inverse(&nan), Err(Error::Argument));
    }

    #[test]
    fn numbers_not_finite_or_of_no_size_are_refused() {
        assert_eq!(translation([f64::NAN, 0.0, 0.0]), Err(Error::Argument));
        assert_eq!(rotation([0.0; 3], [0.0; 3], 1.0), Err(Error::Argument));
        assert_eq!(
            rotation([0.0; 3], [0.0, 0.0, 1.0], f64::INFINITY),
            Err(Error::Argument)
        );
        assert_eq!(scaling([0.0; 3], 0.0), Err(Error::Argument));
        assert_eq!(scaling([0.0; 3], -1.0), Err(Error::Argument));
        assert_eq!(scaling([0.0; 3], f64::NAN), Err(Error::Argument));
        assert_eq!(scaling([f64::NAN, 0.0, 0.0], 2.0), Err(Error::Argument));
        assert_eq!(reflection([0.0; 3], [0.0; 3]), Err(Error::Argument));
        assert_eq!(
            reflection([0.0, f64::NAN, 0.0], [0.0, 1.0, 0.0]),
            Err(Error::Argument)
        );
        // a stack whose numbers overflow
        let far = translation([1e308, 0.0, 0.0]).unwrap();
        assert_eq!(then(&far, &far), Err(Error::Argument));
    }

    #[test]
    fn distance_along_is_signed_and_ignores_the_sideways_offset() {
        let (o, d) = ([1.0, 2.0, 3.0], [0.0, 1.0, 0.0]);
        assert!((distance_along(o, d, [9.0, 6.0, -4.0]) - 4.0).abs() < 1e-12);
        assert!((distance_along(o, d, [1.0, -1.0, 3.0]) + 3.0).abs() < 1e-12);
        assert_eq!(distance_along(o, d, o), 0.0);
    }

    /// A picture 2:1 on a 40 mm bottom edge is 20 mm high, on the edge's left; a top-left point
    /// stretches it; corners on one line give none.
    #[test]
    fn rect_of_aspect_follows_its_bottom_edge_and_its_shape_or_top_corner() {
        assert_eq!(
            rect_of_aspect([0.0, 0.0], [40.0, 0.0], None, 0.5),
            Some([[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]])
        );
        assert_eq!(
            rect_of_aspect([0.0, 0.0], [40.0, 0.0], Some([0.0, 30.0]), 0.5),
            Some([[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]])
        );
        assert_eq!(rect_of_aspect([0.0, 0.0], [0.0, 0.0], None, 0.5), None);
        assert_eq!(
            rect_of_aspect([0.0, 0.0], [40.0, 0.0], Some([20.0, 0.0]), 0.5),
            None
        );
        assert_eq!(
            rect_of_aspect([f64::NAN, 0.0], [40.0, 0.0], None, 0.5),
            None
        );
    }

    /// A 2:1 picture on a 40 mm edge in the XZ plane fits a frame 20 mm high, and one 30 mm high
    /// stretches it; a top-left corner on the bottom edge's line gives no frame.
    #[test]
    fn fit_aspect_fits_a_frame_of_its_shape_and_a_taller_one_stretches_it() {
        let (bl, br) = ([0.0, 0.0, 0.0], [40.0, 0.0, 0.0]);
        assert_eq!(
            fit_aspect(bl, br, [0.0, 0.0, 20.0], 0.5),
            Some((40.0, false))
        );
        assert_eq!(
            fit_aspect(bl, br, [0.0, 0.0, 30.0], 0.5),
            Some((40.0, true))
        );
        assert_eq!(fit_aspect(bl, br, [20.0, 0.0, 0.0], 0.5), None);
    }

    /// A 10 mm square at z = 5 lifted 0.2 mm: the front 0.2 mm above, the back 0.2 mm below.
    #[test]
    fn an_offset_quad_lies_either_side_of_its_plane() {
        let square = [
            [0.0, 0.0, 5.0],
            [10.0, 0.0, 5.0],
            [10.0, 10.0, 5.0],
            [0.0, 10.0, 5.0],
        ];
        let (n, front, back) = offset_quad(square, 0.2).unwrap();
        assert_eq!(n, [0.0, 0.0, 1.0]);
        assert!(front
            .iter()
            .zip(square)
            .all(|(f, s)| near(*f, [s[0], s[1], 5.2], 1e-12)));
        assert!(back
            .iter()
            .zip(square)
            .all(|(b, s)| near(*b, [s[0], s[1], 4.8], 1e-12)));
        assert_eq!(offset_quad([[1.0, 1.0, 1.0]; 4], 0.2), None);
        assert_eq!(offset_quad(square, f64::NAN), None);
        assert_eq!(
            parallelogram_point([1.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 2.0, 0.0], 0.5, 0.25),
            [3.0, 0.5, 0.0]
        );
        let moved = translation([1.0, 2.0, 3.0]).unwrap();
        assert_eq!(apply_point(&moved, [1.0, 1.0, 1.0]), [2.0, 3.0, 4.0]);
    }

    #[test]
    fn span_along_takes_the_box_corners_either_way_round_and_refuses_what_is_not_finite() {
        let (o, d) = ([1.0, 1.0, 1.0], [1.0, 2.0, 2.0]);
        assert_eq!(
            span_along([-1.0, 0.0, 2.0], [3.0, 5.0, 4.0], o, d),
            Ok([-2.0, 16.0])
        );
        assert_eq!(
            span_along([3.0, 5.0, 4.0], [-1.0, 0.0, 2.0], o, d),
            Ok([-2.0, 16.0])
        );
        assert_eq!(
            span_along([0.0; 3], [1.0; 3], o, [0.0, f64::NAN, 1.0]),
            Err(Error::Argument)
        );
        assert_eq!(
            span_along([0.0; 3], [f64::INFINITY; 3], o, d),
            Err(Error::Argument)
        );
        assert_eq!(
            span_along([0.0; 3], [f64::MAX; 3], o, d),
            Err(Error::Argument)
        );
    }

    /// An axis comes out unit and pointing its largest component positive, whichever way it
    /// was given; a direction too short or not finite has none.
    #[test]
    fn unit_axis_direction_is_unit_and_oriented() {
        assert_eq!(
            unit_axis_direction([0.0, -2.0, 0.0], 1e-9),
            Some([0.0, 1.0, 0.0])
        );
        assert_eq!(
            unit_axis_direction([0.0, 0.0, 4.0], 1e-9),
            Some([0.0, 0.0, 1.0])
        );
        let d = unit_axis_direction([-3.0, 4.0, 0.0], 1e-9).unwrap_or([0.0; 3]);
        assert!(near(d, [-0.6, 0.8, 0.0], 1e-15), "{d:?}");
        assert_eq!(unit_axis_direction([0.0; 3], 1e-9), None);
        assert_eq!(unit_axis_direction([1e-10, 0.0, 0.0], 1e-9), None);
        assert_eq!(unit_axis_direction([f64::NAN, 1.0, 0.0], 1e-9), None);
        assert_eq!(unit_axis_direction([f64::INFINITY, 0.0, 0.0], 1e-9), None);
    }

    #[test]
    fn ray_meets_box_handles_hits_misses_and_non_finite_inputs() {
        let (min, max) = ([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        assert!(ray_meets_box(
            min,
            max,
            [5.0, 5.0, 50.0],
            [0.0, 0.0, -1.0],
            1e-6
        ));
        assert!(ray_meets_box(
            min,
            max,
            [5.0, 5.0, 5.0],
            [1.0, 0.0, 0.0],
            1e-6
        ));
        assert!(!ray_meets_box(
            min,
            max,
            [5.0, 5.0, 50.0],
            [0.0, 0.0, 1.0],
            1e-6
        ));
        assert!(!ray_meets_box(
            min,
            max,
            [25.0, 5.0, 50.0],
            [0.0, 0.0, -1.0],
            1e-6
        ));
        let nan_min = [f64::NAN, 0.0, 0.0];
        assert!(ray_meets_box(
            nan_min,
            max,
            [5.0, 5.0, 50.0],
            [0.0, 0.0, -1.0],
            1e-6
        ));
    }

    /// The entry is the kernel's: the distance to the padded box (pad 1e-4 here), 0 from
    /// inside, `None` where the ray misses, conservative on non-finite inputs.
    #[test]
    fn ray_box_entry_is_the_distance_to_the_padded_box() {
        let (min, max) = ([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let entry = ray_box_entry(min, max, [5.0, 5.0, 50.0], [0.0, 0.0, -3.0], 1e-6);
        assert!(
            entry.is_some_and(|t| (t - (40.0 - 1e-4)).abs() < 1e-9),
            "{entry:?}"
        );
        assert_eq!(
            ray_box_entry(min, max, [5.0, 5.0, 5.0], [1.0, 0.0, 0.0], 1e-6),
            Some(0.0)
        );
        assert_eq!(
            ray_box_entry(min, max, [5.0, 5.0, 50.0], [0.0, 0.0, 1.0], 1e-6),
            None
        );
        assert_eq!(
            ray_box_entry(min, max, [25.0, 5.0, 50.0], [0.0, 0.0, -1.0], 1e-6),
            None
        );
        assert_eq!(
            ray_box_entry(
                [f64::NAN, 0.0, 0.0],
                max,
                [5.0, 5.0, 50.0],
                [0.0, 0.0, -1.0],
                1e-6
            ),
            Some(0.0)
        );
    }

    /// The box test is the kernel's ([`Extent3d::may_reach_point`], tested there), on the box
    /// and point as given (#29324).
    #[test]
    fn point_may_reach_box_forwards_to_the_kernel() {
        let (min, max) = ([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        assert!(point_may_reach_box(min, max, [11.0, 5.0, 5.0], 1.0));
        assert!(!point_may_reach_box(min, max, [11.1, 5.0, 5.0], 1.0));
        assert!(!point_may_reach_box(min, max, [5.0, 5.0, -2.0], 1.0));
        assert!(point_may_reach_box(min, max, [f64::NAN, 5.0, 5.0], 1.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
