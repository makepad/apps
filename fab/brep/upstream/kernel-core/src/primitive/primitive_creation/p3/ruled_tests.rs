
    use super::*;
    use crate::geom::extent1d::Extent1d;

    /// #25333: the ellipse of semi-axes 30 and 20 (a rational quadratic, closed, its
    /// parameter only `C1` at its quarters) and its inward offset by 25 tan 3 degrees as the
    /// taper fits it (a cubic Hermite fit at a thousandth of the B-rep tolerance 1e-5). Reducing
    /// that fit's degree within the tolerance kinks it, so the reduction is refused and the fit
    /// kept; the two are then refitted as polynomial cubics on one knot vector, each within a
    /// tenth of the tolerance of its source, and the offset's rail still closes tangent
    /// continuous where the ellipse does.
    #[test]
    fn a_drafted_ellipse_is_ruled_from_smooth_shared_rails() -> Result<()> {
        use crate::curve::curve::ApproximateCurveOptions;
        use crate::curve::offset_curve::OffsetCurve;
        let r = core::f64::consts::FRAC_1_SQRT_2;
        let (a, b) = (30.0, 20.0);
        let corners = [
            (a, 0.0, 1.0),
            (a, b, r),
            (0.0, b, 1.0),
            (-a, b, r),
            (-a, 0.0, 1.0),
            (-a, -b, r),
            (0.0, -b, 1.0),
            (a, -b, r),
            (a, 0.0, 1.0),
        ];
        let points = corners
            .iter()
            .map(|&(x, y, w)| CPoint::new(x * w, y * w, 0.0, w))
            .collect();
        let knots = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let ellipse = BSplineCurve::from_gw_nurb(3, &Nurb::new(points, 2, knots)?);
        assert!(ellipse.is_rational()?);
        let k = Kernel::default();
        let tol = 1e-5;
        let interval = ellipse.natural_interval();
        let exact = Curve::from(OffsetCurve::new(
            3,
            Curve::from(ellipse.clone()),
            interval,
            Vec3::Z,
            25.0 * crate::math::det::tan(3.0_f64.to_radians()),
            false,
        )?);
        let fit = exact.approximate_curve(
            &k,
            &[interval.min(), interval.max()],
            0.001 * tol,
            &ApproximateCurveOptions::default(),
        )?;
        let crate::curve::curve::CurveKind::BSpline(hermite) = fit.curve.into_kind() else {
            return Err(SolidError::sm_err("the offset's fit is not a B-spline"));
        };

        // the reduction kinks the fit: refused, the fit kept as it was
        let mut offset = hermite.clone();
        assert!(reduce_keeping_tangents(&mut offset, tol)?);
        assert_eq!(offset.degree()?, 3);
        assert_eq!(
            offset.number_control_points()?,
            hermite.number_control_points()?
        );

        let (rail, generator) = shared_rails(&offset, &ellipse, RAIL_TOLERANCE * tol)?
            .ok_or_else(|| SolidError::sm_err("no shared rails"))?;
        for c in [&rail, &generator] {
            assert_eq!(c.degree()?, 3);
            assert!(!c.is_rational()?);
        }
        assert_eq!(rail.knots(None)?, generator.knots(None)?);
        // fewer control points than the fit
        assert!(rail.number_control_points()? < hermite.number_control_points()?);
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            assert!(rail.evaluate_point(t)?.distance(offset.evaluate_point(t)?) <= 0.1 * tol);
            assert!(
                generator
                    .evaluate_point(t)?
                    .distance(ellipse.evaluate_point(t)?)
                    <= 0.1 * tol
            );
        }
        // closed and tangent continuous across the seam, as the ellipse
        assert!(
            rail.evaluate_point(0.0)?
                .distance(rail.evaluate_point(1.0)?)
                < 1e-12
        );
        let (start, end) = (
            derivative(&rail, 0.0, false)?,
            derivative(&rail, 1.0, true)?,
        );
        assert!(turn(start, end) < REDUCED_TURN);
        // and at the quarters, where the pieces join
        for q in [0.25, 0.5, 0.75] {
            let turned = turn(derivative(&rail, q, true)?, derivative(&rail, q, false)?);
            assert!(turned < REDUCED_TURN, "{q}: {turned}");
        }
        Ok(())
    }

    #[test]
    fn missing_face_keeps_the_transform_and_marriage_side_effect() -> Result<()> {
        let mut offset = BSplineCurve::create_line_segment(3, Vec3::Y, Vec3::X + Vec3::Y)?;
        let mut generators = [
            BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X)?,
            BSplineCurve::create_line_segment(3, Vec3::X, Vec3::X + Vec3::Y)?,
        ];
        let map = OffsetMapAttribute::new(0, false, false, 0, 0, 1, None, 0.0);
        let mut unmarried = [false, true];
        let mut missing = false;
        let mut movement = Axis2Placement::IDENTITY;
        movement.translate(2.0 * Vec3::Z);
        let k = Kernel::default();
        let result = ruled_surface_from_offset(
            &k,
            &mut offset,
            Some(map),
            &mut generators,
            [Extent1d::from_min_max(0.0, 1.0); 2],
            false,
            &mut unmarried,
            &mut missing,
            OffsetRuleOptions {
                tolerance: 1e-5,
                same_point_tolerance: 1e-8,
                offset: 1.0,
                movement,
                surface_intersection: false,
            },
        );
        let error = result.err().ok_or_else(|| SolidError::sm_err("test"))?;
        assert_eq!(
            error.primitive_failure(),
            Some(&PrimitiveFailure::OffsetFacesMissing)
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
        assert!(missing);
        assert_eq!(unmarried, [false, true]);
        assert_eq!(offset.evaluate_point(0.0)?, Vec3::Y + 2.0 * Vec3::Z);
        Ok(())
    }

    /// A missing offset map and an index outside the generators are the caller's input:
    /// refused by name, of class `InvalidInput`, with the `SM_ERR` they replaced; two rule
    /// curves both shorter than twice the tolerance are degenerate.
    #[test]
    fn a_missing_or_wrong_offset_map_is_refused_by_name() -> Result<()> {
        use crate::error::ErrorKind;
        let k = Kernel::default();
        let failure = |map: Option<OffsetMapAttribute>,
                       tolerance: f64|
         -> Result<(PrimitiveFailure, ErrorKind)> {
            let mut offset = BSplineCurve::create_line_segment(3, Vec3::Y, Vec3::X + Vec3::Y)?;
            let mut generators = [
                BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X)?,
                BSplineCurve::create_line_segment(3, Vec3::X, Vec3::X + Vec3::Y)?,
            ];
            let error = ruled_surface_from_offset(
                &k,
                &mut offset,
                map,
                &mut generators,
                [Extent1d::from_min_max(0.0, 1.0); 2],
                false,
                &mut [true, true],
                &mut false,
                OffsetRuleOptions {
                    tolerance,
                    same_point_tolerance: 1e-8,
                    offset: 1.0,
                    movement: Axis2Placement::IDENTITY,
                    surface_intersection: false,
                },
            )
            .err()
            .ok_or_else(|| SolidError::sm_err("test"))?;
            assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
            let cause = error
                .primitive_failure()
                .copied()
                .ok_or_else(|| SolidError::sm_err("test"))?;
            Ok((cause, error.kind()))
        };
        let refused = |cause: PrimitiveFailure| (cause, ErrorKind::InvalidInput);
        assert_eq!(
            failure(None, 1e-5)?,
            refused(PrimitiveFailure::OffsetMapMissing)
        );
        let map = OffsetMapAttribute::new(0, false, false, 0, 5, 1, None, 0.0);
        assert_eq!(
            failure(Some(map), 1e-5)?,
            refused(PrimitiveFailure::OffsetMapIndexOutOfRange { index: 5, len: 2 })
        );
        // a corner's other curve
        let corner = OffsetMapAttribute::new(0, true, false, 0, 0, 5, None, 0.0);
        assert_eq!(
            failure(Some(corner), 1e-5)?,
            refused(PrimitiveFailure::OffsetMapIndexOutOfRange { index: 5, len: 2 })
        );
        // the unit offset and generator, both shorter than twice a tolerance of 1
        let map = OffsetMapAttribute::new(0, false, false, 0, 0, 1, None, 0.0);
        match failure(Some(map), 1.0)? {
            (
                PrimitiveFailure::RuledSidesTooShort {
                    lengths: [offset, generator],
                    minimum,
                },
                ErrorKind::Degenerate,
            ) => {
                assert_eq!(minimum, 2.0);
                assert!((offset - 1.0).abs() < 1e-9 && (generator - 1.0).abs() < 1e-9);
            }
            other => panic!("{other:?}"),
        }
        Ok(())
    }

    /// #26829: a quarter of an ellipse (one rational quadratic span) raised to cubic and
    /// refined onto other knots is recognized as that quarter refined, so the wall keeps the
    /// quarter as its edge; the same net with one control point moved by ten times the bound,
    /// or the quarter on another parameter interval, is not.
    #[test]
    fn a_rail_is_its_generator_only_when_refined() -> Result<()> {
        let r = core::f64::consts::FRAC_1_SQRT_2;
        let quarter = |scale: f64| -> Result<BSplineCurve> {
            let points = [(4.875, 0.0, 1.0), (4.875, 18.0, r), (0.0, 18.0, 1.0)]
                .iter()
                .map(|&(x, y, w)| CPoint::new((85.5 + x) * w, y * w, 0.0, w))
                .collect();
            let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0].map(|t| t * scale).to_vec();
            Ok(BSplineCurve::from_gw_nurb(3, &Nurb::new(points, 2, knots)?))
        };
        let generator = quarter(1.0)?;
        let mut rail = generator.clone();
        rail.degree_elevate(3)?;
        rail.insert_knots(&[0.125, 0.25, 0.25, 0.5, 0.7])?;
        let tolerance = RAIL_TOLERANCE * 1e-6;
        assert!(is_refinement(&generator, &rail, tolerance)?);

        let mut points = rail.control_points()?.to_vec();
        let moved = points
            .get_mut(3)
            .ok_or_else(|| SolidError::sm_err("no point"))?;
        moved.y += 10.0 * tolerance * moved.w;
        let (knots, multiplicities) = rail.knots(None)?;
        let full = knots
            .iter()
            .zip(&multiplicities)
            .flat_map(|(&t, &m)| core::iter::repeat_n(t, m))
            .collect();
        let off = BSplineCurve::from_gw_nurb(3, &Nurb::new(points, 3, full)?);
        assert!(!is_refinement(&generator, &off, tolerance)?);

        let mut stretched = quarter(2.0)?;
        stretched.degree_elevate(3)?;
        assert!(!is_refinement(&generator, &stretched, tolerance)?);
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
