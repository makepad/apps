
    use super::*;
    use crate::geom::extent1d::Extent1d;

    /// A sweep without profiles is the caller's input: refused by name, of class
    /// `InvalidInput`, with the `SM_ERR` it replaced.
    #[test]
    fn a_sweep_without_profiles_is_refused_by_name() -> Result<()> {
        let k = Kernel::default();
        let path = BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::Z)?;
        let error = prepare_curve_sweep(&k, &[], &path, None, None, SweepOptions::default(), false)
            .err()
            .ok_or_else(|| SolidError::sm_err("test"))?;
        assert_eq!(
            error.primitive_failure(),
            Some(&PrimitiveFailure::NoProfiles)
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        Ok(())
    }

    #[test]
    fn preparation_keeps_analytic_scale_reference() -> Result<()> {
        use crate::curve::line::Line;

        let k = Kernel::default();
        // Imported analytic data and its cached NURB can differ in the last bits.
        // The scale curve moves from distance 1 to distance 2 from x = 2.
        let point = Vec3::new(2.0, 0.0, 0.0);
        let cached_point = Vec3::new(f64::from_bits(point.x.to_bits() + 2), 0.0, 0.0);
        let reference = Curve::from(Line::from_parts(
            BSplineCurve::create_line_segment(3, cached_point, cached_point + Vec3::Z)?,
            point,
            Vec3::Z,
            Extent1d::from_min_max(0.0, 1.0),
            1.0,
            false,
        ));
        let path = BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::Z)?;
        let scale = BSplineCurve::create_line_segment(
            3,
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 1.0),
        )?;
        let profiles = [Some(Curve::from(path.clone()))];
        let prepare = |reference: &Curve| -> Result<BSplineCurve> {
            Ok(prepare_curve_sweep(
                &k,
                &profiles,
                &path,
                Some(reference),
                Some(&scale),
                SweepOptions::default(),
                false,
            )?
            .scale
            .expect("both scaling inputs produce a scale law"))
        };
        let analytic = prepare(&reference)?;
        assert_eq!(
            analytic.evaluate_point(analytic.natural_interval().max())?,
            Vec3::new(2.0, 2.0, 2.0)
        );
        // Slicing the caller's reference must fail the exact endpoint assertion.
        let sliced = prepare(&Curve::from(bspline(&reference).unwrap()))?;
        assert_ne!(
            sliced.evaluate_point(sliced.natural_interval().max())?,
            Vec3::new(2.0, 2.0, 2.0)
        );
        Ok(())
    }

    /// The #434 half circle in the XY plane, start tangent +Y, with a 60-high wall profile
    /// at its start: the largest `|z|` of the prepared path's samples and the prepared
    /// profile's height vector.
    fn issue_434_half_circle_frame(k: &Kernel) -> Result<(f64, Vec3)> {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::p1::NurbCircleParam;

        let path = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y),
            50.0,
            0.0,
            180.0,
            NurbCircleParam::Quadratic,
        )?;
        // The wall's height: 60 along world z in the plane through the path start that is
        // perpendicular to the tangent.
        let vertical = Curve::from(BSplineCurve::create_line_segment(
            3,
            Vec3::new(44.0, 0.0, 0.0),
            Vec3::new(44.0, 0.0, 60.0),
        )?);
        let prepared = prepare_curve_sweep(
            k,
            &[Some(vertical)],
            &path,
            None,
            None,
            SweepOptions::default(),
            false,
        )?;
        let domain = prepared.path.natural_interval();
        let mut max_z = 0.0_f64;
        for step in 0..=8 {
            let t = domain.evaluate(f64::from(step) / 8.0);
            max_z = max_z.max(prepared.path.evaluate_point(t)?.z.abs());
        }
        let profile = prepared
            .profiles
            .first()
            .ok_or_else(|| SolidError::sm_err("no prepared profile"))?;
        let profile_domain = profile.natural_interval();
        let start = profile.evaluate_point(profile_domain.min())?;
        let end = profile.evaluate_point(profile_domain.max())?;
        Ok((max_z, end - start))
    }

    /// The frame's z is the path plane's normal (WR-407, #434): the path is turned into the
    /// global XY plane and the wall's height is the frame's fixed z. Upstream's
    /// `MakeUnitOrthoVectors` of the +Y start tangent put the frame's z in the path's plane
    /// instead, so the path stayed off z = 0.
    #[test]
    fn issue_434_planar_path_frame_keeps_the_plane_normal_as_the_frame_z() -> Result<()> {
        let k = Kernel::default();
        let (max_z, height) = issue_434_half_circle_frame(&k)?;
        assert!(max_z < 1e-12, "path leaves the frame's plane by {max_z}");
        // (the frame's handedness may turn the height down; the sweep frame it is carried
        // on flips with it, so the solid is the same)
        assert!((height.length() - 60.0).abs() < 1e-12, "{height:?}");
        assert!(
            height.x.abs() < 1e-12 && height.y.abs() < 1e-12,
            "{height:?}"
        );
        Ok(())
    }

    #[test]
    fn preparation_preserves_inputs_and_recovers_the_original_path() -> Result<()> {
        let k = Kernel::default();
        let start = Vec3::new(3.0, 4.0, 5.0);
        let path = BSplineCurve::create_line_segment(3, start, start + 2.0 * Vec3::Z)?;
        let profile = Curve::from(BSplineCurve::create_line_segment(
            3,
            Vec3::Y,
            Vec3::Y + Vec3::X,
        )?);
        let prepared = prepare_curve_sweep(
            &k,
            &[Some(profile.clone())],
            &path,
            None,
            None,
            SweepOptions::default(),
            false,
        )?;
        let domain = prepared.path.natural_interval();
        let placed_start = prepared.path.evaluate_point(domain.min())?;
        let placed_end = prepared.path.evaluate_point(domain.max())?;
        assert!(placed_start.length() < 1e-12);
        assert!((placed_end - 2.0 * Vec3::X).length() < 1e-12);
        let original_start = prepared
            .path_back
            .transform_point(prepared.rotation_back.transform_point(placed_start));
        assert!((original_start - start).length() < 1e-12);
        assert_eq!(path.evaluate_point(path.natural_interval().min())?, start);
        assert_eq!(
            profile.evaluate_point(&k, profile.natural_interval().min())?,
            Vec3::Y
        );
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
