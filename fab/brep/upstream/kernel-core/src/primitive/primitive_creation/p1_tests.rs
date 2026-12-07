
    use super::*;

    /// #483: a failed evaluation stops pivot selection and path extension (pinned
    /// v1.0.1 went on with an undefined point or the unextended curve).
    #[test]
    fn audit_483_pivot_and_extensions_stop_at_failed_evaluations() {
        let empty = BSplineCurve::default();
        let line = BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap();
        let error = empty
            .evaluate_point(empty.natural_interval().min())
            .unwrap_err();
        assert_eq!(find_pivot_point(&empty, &line, 1e-9).unwrap_err(), error);
        let error = empty
            .evaluate(empty.natural_interval().max(), 1, true, false)
            .unwrap_err();
        assert_eq!(
            extend_path_curves(&[empty, line.clone()], false, false, 1.0).unwrap_err(),
            error
        );
        assert_eq!(find_pivot_point(&line, &line, 1e-9).unwrap(), Vec3::ZERO);
    }

    /// #483 (golden `primitive.primitive_creation_p1` `overflow_regression_670`): a
    /// closed three-segment path whose middle segment starts at z = 1e300 cannot be
    /// extended G1 by distance, and the extension's failure is returned. Pinned v1.0.1 returned
    /// the path with that segment unextended and its neighbours extended.
    #[test]
    fn audit_483_failed_path_extension_is_returned() {
        let seg = |a: [f64; 3], b: [f64; 3]| {
            BSplineCurve::create_line_segment(3, Vec3::from(a), Vec3::from(b)).unwrap()
        };
        let paths = [
            seg(
                [8.463316776236837, 9.962676501552348, -1.097851854041119],
                [-3.480852811496053, -0.8787416910270665, 0.5224868787972241],
            ),
            seg(
                [6.0194032158155935, 0.346924934305175, 1e300],
                [1.2006966409291042, 3.9947177770264126, -0.5641750374449312],
            ),
            seg(
                [-8.300653384655007, 9.139910258739441, -1.1282192504676445],
                [1.6397765722769755, 6.9770475432174734, -9.89458858769343],
            ),
        ];
        let error = extend_path_curves(&paths, true, false, 0.15824074046667785).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("create_extended_curve_by_distance"),
            "{error}"
        );
    }

    #[test]
    fn audit_483_placement_read_failures_keep_the_successful_prefix() {
        let k = Kernel::default();
        let profile =
            Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
        let path = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::Z).unwrap());
        let expected = compute_crvs_normal(&k, std::slice::from_ref(&profile)).unwrap_err();
        let mut output = Vec::new();
        assert_eq!(
            position_profile_curves(&k, &[profile], 1e-9, &path, &mut output).unwrap_err(),
            expected
        );
        assert_eq!(output.len(), 1);
        assert_eq!(
            output[0].evaluate_point(&k, 0.0).unwrap(),
            Vec3::new(-0.5, 0.0, 0.0)
        );
    }

    #[test]
    fn audit_483_placement_rejects_failed_box_before_appending_copy() {
        let k = Kernel::default();
        let bad = Curve::from(BSplineCurve::default());
        let path = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::Z).unwrap());
        let expected = bad
            .calculate_bounding_box(
                &k,
                &bad.natural_interval(),
                BoundingBoxRequest {
                    normal: true,
                    ..Default::default()
                },
                true,
            )
            .unwrap_err();
        let mut output = vec![path.clone()];
        let result = position_profile_curves(&k, &[bad], 1e-9, &path, &mut output);
        assert_eq!(result.unwrap_err(), expected);
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].evaluate_point(&k, 0.0).unwrap(), Vec3::ZERO);
    }

    use crate::nurbs::b_spline_curve::p1::NurbCircleParam;

    type PlacementCase = (f64, [f64; 3], [f64; 3], [f64; 3], f64);

    /// The four `overflow_regression_*` profile placements of
    /// `fixtures/primitive.primitive_creation_p1/overflow.json`: `(tol, path start,
    /// path end, profile circle centre, profile radius)`. Each path start tangent has a
    /// `1e300` component, so its squared length overflows and `Unitize` underflows to
    /// zero, which makes `MakeUnitOrthoVectors` fail `SM_ERR`.
    const WR632_CASES: [PlacementCase; 4] = [
        (
            -0.069_325_498_820_103_3,
            [-1e300, 4.088_518_620_795_586, -2.376_803_691_591_771],
            [
                8.077_343_844_368_341,
                6.980_437_345_869_189_5,
                7.320_032_911_063_913,
            ],
            [
                -0.376_002_347_473_951_56,
                5.821_770_650_932_066,
                8.145_188_887_399_406,
            ],
            1.357_225_096_972_516_8,
        ),
        (
            -0.409_285_870_604_335_2,
            [
                -3.871_788_481_168_059,
                -2.426_025_440_916_085,
                -3.661_284_586_455_48,
            ],
            [7.219_749_520_839_942, 9.192_338_292_919_843, -1e300],
            [
                0.863_890_823_361_739_3,
                1.465_661_568_387_297,
                7.548_857_400_571_528,
            ],
            3.251_486_071_077_096,
        ),
        (
            -0.042_746_787_759_025_96,
            [-1.717_673_732_024_804, -1e300, 0.935_719_246_946_193],
            [
                9.039_050_828_860_168,
                6.705_299_766_279_547_5,
                6.208_417_859_911_531,
            ],
            [
                6.977_017_153_053_087,
                -7.350_041_583_436_151,
                -9.693_389_675_986_875,
            ],
            1.882_199_741_104_367_4,
        ),
        (
            -0.127_695_474_602_225_4,
            [
                0.146_017_618_101_694_78,
                -0.090_930_075_154_402_88,
                2.455_375_303_305_535_4,
            ],
            [6.960_420_164_133_81, 8.610_376_323_133_508, -1e300],
            [
                7.324_085_420_004_415,
                2.267_170_066_085_890_7,
                -2.984_613_673_153_746_5,
            ],
            2.914_330_324_270_461_7,
        ),
    ];

    fn path_curve(start: [f64; 3], end: [f64; 3]) -> Curve {
        let [sx, sy, sz] = start;
        let [ex, ey, ez] = end;
        Curve::from(
            BSplineCurve::create_line_segment(3, Point3::new(sx, sy, sz), Point3::new(ex, ey, ez))
                .expect("path line"),
        )
    }

    fn circle_profile(centre: [f64; 3], radius: f64) -> Curve {
        let [x, y, z] = centre;
        Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::new(Point3::new(x, y, z), Vec3::X, Vec3::Y),
                radius,
                0.0,
                360.0,
                NurbCircleParam::Quadratic,
            )
            .expect("profile circle"),
        )
    }

    fn marker() -> Curve {
        path_curve([10.0, 0.0, 0.0], [11.0, 0.0, 0.0])
    }

    fn samples(k: &Kernel, curve: &Curve) -> Vec<Vec3> {
        let interval = curve.natural_interval();
        (0..=4)
            .map(|i| {
                let values = curve
                    .evaluate(k, interval.evaluate(f64::from(i) / 4.0), 1, true, true)
                    .expect("sample");
                *values.first().expect("position")
            })
            .collect()
    }

    /// The pinned C++ ignores the placement statuses; the placement returns the first
    /// one (`MakeUnitOrthoVectors`, after the two transforms that precede it) and leaves
    /// the edits already made, including the caller's pre-existing output entries.
    #[test]
    fn wr632_returns_first_failed_placement_status_and_keeps_edits() {
        for (tol, start, end, centre, radius) in WR632_CASES {
            let path = path_curve(start, end);
            let profiles = [circle_profile(centre, radius)];
            let before = samples(&Kernel::default(), &profiles[0]);
            let marker_before = samples(&Kernel::default(), &marker());

            let k = Kernel::default();
            let mut output = vec![marker()];
            let error = position_profile_curves(&k, &profiles, tol, &path, &mut output)
                .expect_err("the failed placement is reported");
            assert_eq!(
                (error.operation(), error.sm_status()),
                (
                    "geom::vector3d::Vec3::make_unit_ortho_vectors",
                    Some(crate::error::SM_ERR)
                ),
                "unexpected first error for {start:?} -> {end:?}"
            );

            // The copies were appended after the caller's entry, and both earlier
            // transforms ran on the whole list before the failure: the profile circle
            // now sits at the origin, not at its fixture centre.
            assert_eq!(output.len(), 2);
            let placed = samples(&k, &output[1]);
            for point in &placed {
                assert!(
                    (point.length() - radius).abs() <= 1e-9 * radius,
                    "profile not translated to the origin: {point:?}"
                );
            }
            assert!(
                Point3::new(centre[0], centre[1], centre[2]).length() > 2.0 * radius,
                "fixture centre too close to the origin to prove the translation"
            );
            assert_ne!(placed, before, "the profile copy was not transformed");
            assert_ne!(
                samples(&k, &output[0]),
                marker_before,
                "the caller's pre-existing output was not transformed"
            );
        }
    }

    /// A well-conditioned path and profile still place: the circle of radius 0.5 about
    /// (1, 2, 0) in z = 0 is moved to the path start (the origin) and stays in the plane
    /// square to the path's tangent, z, so every point is 0.5 from the origin at z = 0.
    #[test]
    fn wr632_well_conditioned_placement_succeeds() {
        let path = path_curve([0.0, 0.0, 0.0], [0.0, 0.0, 5.0]);
        let profiles = [circle_profile([1.0, 2.0, 0.0], 0.5)];

        let k = Kernel::default();
        let mut placed = Vec::new();
        position_profile_curves(&k, &profiles, 1e-9, &path, &mut placed)
            .expect("well-conditioned placement");

        assert_eq!(placed.len(), 1);
        for point in samples(&k, &placed[0]) {
            assert!((point.length() - 0.5).abs() <= 1e-12, "{point:?}");
            assert!(point.z.abs() <= 1e-12, "{point:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
