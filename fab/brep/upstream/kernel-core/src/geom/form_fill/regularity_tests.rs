
    use super::*;

    fn polynomial(degree: [usize; 2], controls: &[[f64; 4]]) -> Result<bool> {
        let [p, q] = degree;
        let u: Vec<_> = std::iter::repeat_n(0.0, p + 1)
            .chain(std::iter::repeat_n(1.0, p + 1))
            .collect();
        let v: Vec<_> = std::iter::repeat_n(0.0, q + 1)
            .chain(std::iter::repeat_n(1.0, q + 1))
            .collect();
        certify(degree, [&u, &v], [p + 1, q + 1], controls)
    }

    #[test]
    fn accepts_a_legal_high_span_planar_cap_with_seven_hundred_eighty_four_cells() {
        // Four source sides each have16 linear pieces. Bottom/right use i/16;
        // reversed top/left use 1-(i/16)^2. Their compatible axes have28 spans.
        let mut breaks = (0..=16).map(|i| f64::from(i) / 16.0).collect::<Vec<_>>();
        breaks.extend((0..=16).map(|i| {
            let t = f64::from(i) / 16.0;
            1.0 - t * t
        }));
        breaks.sort_by(f64::total_cmp);
        breaks.dedup();
        assert_eq!(breaks.len(), 29);
        assert_eq!((breaks.len() - 1) * (breaks.len() - 1), 784);
        let knots = std::iter::once(0.0)
            .chain(breaks.iter().copied())
            .chain(std::iter::once(1.0))
            .collect::<Vec<_>>();
        let controls = breaks
            .iter()
            .flat_map(|&v| breaks.iter().map(move |&u| [u, v, 0.0, 1.0]))
            .collect::<Vec<_>>();
        assert_eq!(controls.len(), 841);
        assert!(certify([1, 1], [&knots, &knots], [29, 29], &controls).unwrap());
    }

    #[test]
    fn exact_corner_qualification_refuses_underflow_overflow_and_nonfinite_intermediates() {
        let origin = [0.0, 0.0, 0.0, 1.0];
        assert!(exact_corner_zero(
            origin,
            [1.0, 0.0, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0]
        ));
        for magnitude in [
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            1e-200,
            1e-160,
            1e200,
            1e300,
        ] {
            // The exact normal is negative and nonzero even if its product
            // underflows to signed zero or overflows in ordinary f64 arithmetic.
            assert!(
                !exact_corner_zero(
                    origin,
                    [magnitude, 0.0, 0.0, 1.0],
                    [0.0, -magnitude, 0.0, 1.0]
                ),
                "magnitude={magnitude}"
            );
        }
        assert!(!exact_corner_zero(
            [f64::MAX, f64::MAX, 0.0, 1.0],
            [-f64::MAX, f64::MAX, 0.0, 1.0],
            [f64::MAX, -f64::MAX, 0.0, 1.0]
        ));
        assert!(!exact_corner_zero(
            [0.0, 0.0, 0.0, 1e200],
            [1e200, 0.0, 0.0, 1e200],
            [0.0, -1e200, 0.0, 1e200]
        ));
    }
    #[test]
    fn refuses_a_narrow_reversal_between_all_twenty_four_normal_samples() {
        let a = 1.0_f64 / 16.0;
        let e = 0.01_f64;
        let k = a * a - e * e;
        let normalization = 1.0 / 3.0 - a + k;
        let x = [
            0.0,
            k / (3.0 * normalization),
            (2.0 * k - a) / (3.0 * normalization),
            1.0,
        ];
        for i in 0..=24 {
            let u = f64::from(i) / 24.0;
            assert!((crate::math::det::powi(u - a, 2) - e * e) / normalization > 0.0);
        }
        assert!(
            -e * e / normalization < 0.0,
            "the interior band reverses orientation"
        );
        let controls: Vec<_> = [0.0, 1.0]
            .into_iter()
            .flat_map(|v| x.map(|x| [x, v, 0.0, 1.0]))
            .collect();
        assert!(!matches!(polynomial([3, 1], &controls), Ok(true)));
    }

    #[test]
    fn accepts_positive_rational_quarter_cylinder_without_dropping_weights() {
        let w = 0.5_f64.sqrt();
        let controls: Vec<_> = [0.0, 1.0]
            .into_iter()
            .flat_map(|v| [[1.0, v, 0.0, 1.0], [w, v * w, w, w], [0.0, v, 1.0, 1.0]])
            .collect();
        assert!(polynomial([2, 1], &controls).unwrap());
    }

    #[test]
    fn accepts_exact_isolated_planar_and_nonplanar_rounded_corners() {
        // S=(u+v, uv+v², z uv). Its directed Z normal is u+v, strictly
        // positive except at the original corner (0,0), including both edge interiors.
        for nonplanar in [false, true] {
            let controls: Vec<_> = (0..3)
                .flat_map(|j| {
                    (0..2).map(move |i| {
                        let (u, v) = (f64::from(i), f64::from(j) / 2.0);
                        [
                            u + v,
                            u * v + if j == 2 { 1.0 } else { 0.0 },
                            if nonplanar { u * v } else { 0.0 },
                            1.0,
                        ]
                    })
                })
                .collect();
            assert!(
                polynomial([1, 2], &controls).unwrap(),
                "nonplanar={nonplanar}"
            );
        }
    }

    /// S=(u+v, uv+v², 0) of the test above, with the control beside the corner
    /// (0,0) along V lifted in Y, then turned about Z and moved by `shift`.
    /// Neither turned nor moved, its directed corner normal is exactly 2*lift.
    fn tangent_corner(lift: f64, turn: f64, shift: [f64; 2]) -> Vec<[f64; 4]> {
        let (sin, cos) = crate::math::det::sin_cos(turn);
        (0..3)
            .flat_map(|j| {
                (0..2).map(move |i| {
                    let (u, v) = (f64::from(i), f64::from(j) / 2.0);
                    let x = u + v;
                    let y = u * v
                        + if j == 2 { 1.0 } else { 0.0 }
                        + if (i, j) == (0, 1) { lift } else { 0.0 };
                    [
                        x * cos - y * sin + shift[0],
                        x * sin + y * cos + shift[1],
                        0.0,
                        1.0,
                    ]
                })
            })
            .collect()
    }

    #[test]
    fn refuses_a_tangent_corner_with_a_second_boundary_crossing_inside_the_corner_join() {
        // S=(u+v, uv+v²-2e(1-u)v(1-v), 0). Its left and bottom sides
        // intersect again at t=2e/(1+2e), strictly inside both source curves.
        // The corner normal is -2e and the (1,1) normal is 2, so this chart
        // must fold even though the entire defect fits in the vertex's ball.
        let e = crate::math::det::powi(2.0_f64, -40);
        let crossing = 2.0 * e / (1.0 + 2.0 * e);
        assert!(crossing > 0.0 && crossing < super::super::CORNER_JOIN_MM);
        let controls = tangent_corner(-e, 0.0, [0.0, 0.0]);
        let ([_, _, z], zero) =
            corner_normal(controls[0], controls[1], controls[2], [1, 2], false).unwrap();
        assert!(!zero && z.hi < 0.0, "the corner normal is reversed: {z:?}");
        assert!(!matches!(polynomial([1, 2], &controls), Ok(true)));
        // Removing the source curve's negative middle control is a different,
        // regular input, with J=u+v. Its uniform change is bounded by e/2.
        // The checker preserves that input instead of treating it as the fold.
        assert!(polynomial([1, 2], &tangent_corner(0.0, 0.0, [0.0, 0.0])).unwrap());
    }

    #[test]
    fn refuses_a_reversed_corner_whose_fold_reaches_past_the_corner_join() {
        // The same corner with a normal of -2^-19 folds the chart out to about
        // 2e-6 mm from the corner, two thousand times the corner join length.
        // Its distance from the vertex does not affect the proof requirement.
        let controls = tangent_corner(-(crate::math::det::powi(2.0_f64, -20)), 0.0, [0.0, 0.0]);
        assert!(!matches!(polynomial([1, 2], &controls), Ok(true)));
    }

    #[test]
    fn rounded_planar_rotations_use_their_actual_corner_orientation() {
        // Turning about a point away from the corner rounds its three collinear
        // controls, which leaves a corner normal of a few ulps with either sign.
        // A negative planar corner normal followed by a positive interior one
        // implies a zero in between. Those rounded inputs are folded surfaces.
        // Regular rounded inputs must still pass, at every whole-degree turn.
        let mut reversed = 0;
        for degrees in 0..360 {
            let controls = tangent_corner(0.0, f64::from(degrees).to_radians(), [37.25, -11.5]);
            let ([_, _, z], _) =
                corner_normal(controls[0], controls[1], controls[2], [1, 2], false).unwrap();
            if z.hi < 0.0 {
                reversed += 1;
                assert!(
                    !matches!(polynomial([1, 2], &controls), Ok(true)),
                    "turned by {degrees} degrees, reversed corner {z:?}"
                );
            } else {
                assert!(
                    polynomial([1, 2], &controls).unwrap(),
                    "turned by {degrees} degrees, corner normal {z:?}"
                );
            }
        }
        assert!(reversed > 0, "no turn reversed the corner normal");
    }

    #[test]
    fn refuses_an_entire_collapsed_edge_despite_exact_zero_corners() {
        let controls = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0, 1.0],
        ];
        assert!(!matches!(polynomial([1, 1], &controls), Ok(true)));
    }

    #[test]
    fn refuses_individually_regular_pieces_with_reversing_c0_seam_normals() {
        let controls: Vec<_> = [0.0, 1.0]
            .into_iter()
            .flat_map(|v| [0.0, 1.0, 0.0].map(|u| [u, v, 0.0, 1.0]))
            .collect();
        assert!(!matches!(
            certify(
                [1, 1],
                [&[0.0, 0.0, 0.5, 1.0, 1.0], &[0.0, 0.0, 1.0, 1.0]],
                [3, 2],
                &controls
            ),
            Ok(true)
        ));
    }

    #[test]
    fn hostile_tensor_sizes_degrees_knots_and_weights_refuse() {
        let controls = [[0.0, 0.0, 0.0, 1.0]; 4];
        let knots = [0.0, 0.0, 1.0, 1.0];
        assert!(certify([usize::MAX, 1], [&knots, &knots], [2, 2], &controls).is_err());
        assert!(certify([1, 1], [&knots, &knots], [usize::MAX, 2], &controls).is_err());
        assert!(certify(
            [1, 1],
            [&[0.0, 0.0, f64::NAN, 1.0], &knots],
            [2, 2],
            &controls
        )
        .is_err());
        let mut negative = controls;
        negative[0][3] = -1.0;
        assert!(polynomial([1, 1], &negative).is_err());
    }

    #[test]
    fn exact_nonzero_rounded_corner_bounds_keep_the_microscopic_normal_rotation() {
        // The first native tile of the retained sculpted rounded-rim cap.
        // Its corner is not singular: X/Y normal components are positive while
        // Z is negative. A centre-only +Z separator cannot prove this whole tile.
        let controls = [
            [
                -14.666666666666666,
                -14.666666666666666,
                0.03333333333333335,
                1.0,
            ],
            [-14.333333333333334, -15.0, 0.03333333333333334, 1.0],
            [-13.916666666666668, -15.25, 0.03229166666666668, 1.0],
            [
                -13.458333333333334,
                -15.416666666666666,
                0.03059895833333334,
                1.0,
            ],
            [-15.0, -14.333333333333334, 0.03333333333333334, 1.0],
            [
                -14.611111111111114,
                -14.611111111111116,
                0.03287037037037038,
                1.0,
            ],
            [
                -14.13888888888889,
                -14.819444444444443,
                0.031495949074074076,
                1.0,
            ],
            [
                -13.625000000000004,
                -14.958333333333334,
                0.029557291666666666,
                1.0,
            ],
            [-15.25, -13.916666666666668, 0.03229166666666668, 1.0],
            [
                -14.819444444444443,
                -14.138888888888891,
                0.031495949074074076,
                1.0,
            ],
            [
                -14.305555555555557,
                -14.305555555555559,
                0.029918981481481484,
                1.0,
            ],
            [-13.75, -14.416666666666664, 0.02786458333333334, 1.0],
            [
                -15.416666666666666,
                -13.458333333333334,
                0.03059895833333334,
                1.0,
            ],
            [
                -14.958333333333336,
                -13.625000000000004,
                0.029557291666666666,
                1.0,
            ],
            [
                -14.416666666666664,
                -13.750000000000002,
                0.02786458333333333,
                1.0,
            ],
            [
                -13.833333333333334,
                -13.833333333333334,
                0.025781250000000006,
                1.0,
            ],
        ];
        let (normal, zero) =
            corner_normal(controls[0], controls[1], controls[4], [3, 3], false).unwrap();
        assert!(!zero);
        assert!(normal[0].lo > 0.0 && normal[1].lo > 0.0 && normal[2].hi < 0.0);
        assert!(normal[0].hi < 1e-15 && normal[2].lo > -1e-12);
        assert!(polynomial([3, 3], &controls).unwrap());
    }

    #[test]
    fn accepts_a_regular_corner_whose_microscopic_normal_opposes_the_centre_on_every_axis() {
        // Before the linear map, S=(u+v, uv+v²-ev, u+v+ev) with e=2^-40 has the
        // normal (e-u-v+ev, -e, u+v-e). Its Y component never vanishes, so S is
        // regular, while X and Z change sign within e of the corner (0,0).
        // M has orthogonal integer rows of length 7: it is 7 times a rotation,
        // exact in f64, and maps the normal n to 7 M n. Its rows applied to that
        // normal give 4s-7e+2ev, -s+7e+3ev and -9s+7e+6ev with s=u+v, so every
        // coordinate of the mapped normal changes sign, and the corner normal
        // 49e(-1,1,1) opposes the centre normal. Halving cannot reach e within
        // the depth limit; only a direction fitted to the corner separates it.
        let e = crate::math::det::powi(2.0_f64, -40);
        let m = [[2.0, 3.0, 6.0], [3.0, -6.0, 2.0], [6.0, 2.0, -3.0]];
        let controls: Vec<_> = (0..3)
            .flat_map(|j| {
                (0..2).map(move |i| {
                    let (u, v) = (f64::from(i), f64::from(j) / 2.0);
                    let s = [
                        u + v,
                        u * v + if j == 2 { 1.0 } else { 0.0 } - e * v,
                        u + v + e * v,
                    ];
                    let [x, y, z] = m.map(|row| row[0] * s[0] + row[1] * s[1] + row[2] * s[2]);
                    [x, y, z, 1.0]
                })
            })
            .collect();
        let (normal, zero) =
            corner_normal(controls[0], controls[1], controls[2], [1, 2], false).unwrap();
        assert!(!zero);
        let expected = [-49.0 * e, 49.0 * e, 49.0 * e];
        for (bound, expected) in normal.iter().zip(expected) {
            assert!(bound.lo <= expected && expected <= bound.hi);
            assert!(bound.hi - bound.lo <= 1e-24);
        }
        assert!(polynomial([1, 2], &controls).unwrap());
    }

    #[test]
    fn equal_angle_direction_faces_three_vectors_and_refuses_dependent_ones() {
        // (1,1,1)/sqrt(3) makes the same angle with each coordinate axis.
        let axes = [[2.0, 0.0, 0.0], [0.0, 1e-20, 0.0], [0.0, 0.0, 1e20]];
        let direction = equal_angle_direction(axes).unwrap();
        for value in direction {
            assert!((value - 1.0 / 3.0_f64.sqrt()).abs() < 1e-15);
        }
        // Reordering changes the orientation of the triple, not the side faced.
        let swapped = equal_angle_direction([axes[1], axes[0], axes[2]]).unwrap();
        for (a, b) in direction.iter().zip(swapped) {
            assert!((a - b).abs() < 1e-15);
        }
        assert!(equal_angle_direction([axes[0], axes[1], [1.0, 1.0, 0.0]]).is_none());
        assert!(equal_angle_direction([axes[0], axes[1], [0.0; 3]]).is_none());
        assert!(equal_angle_direction([axes[0], axes[1], [f64::NAN, 0.0, 1.0]]).is_none());
    }

    #[test]
    fn exact_original_end_normals_survive_simple_knot_restriction_with_both_end_signs() {
        let knots = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let stations = [0.0, 0.25, 0.75, 1.0];
        let controls = stations
            .iter()
            .flat_map(|&v| stations.iter().map(move |&u| [u, v, 0.0, 1.0]))
            .collect::<Vec<_>>();
        for right in [false, true] {
            for top in [false, true] {
                let i = if right { 3 } else { 0 };
                let j = if top { 3 } else { 0 };
                let iu = if right { 2 } else { 1 };
                let jv = if top { 2 } else { 1 };
                let (normal, zero) = corner_normal(
                    controls[i + 4 * j],
                    controls[iu + 4 * j],
                    controls[i + 4 * jv],
                    [2, 2],
                    right != top,
                )
                .unwrap();
                assert!(!zero);
                assert_eq!(normal[0].pair(), [0.0; 2]);
                assert_eq!(normal[1].pair(), [0.0; 2]);
                assert!(normal[2].lo > 0.0 && normal[2].lo <= 0.25 && normal[2].hi >= 0.25);
            }
        }
        assert!(certify([2, 2], [&knots, &knots], [4, 4], &controls).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
