
    use super::*;
    use crate::geom::extent1d::Extent1d;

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

    /// An outward draft of a half disc (a line and an arc closing the loop) with
    /// linear-extension corners and both caps is a closed solid with the opt-in:
    /// each corner rules to its own joint (WR-402).
    #[test]
    fn issue_479_two_curve_loop_taper_is_closed() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        use crate::primitive::api_curves::{create_arc, create_line_segment};
        use crate::sweep::api_brep::create_taper_extrude;
        use crate::topology::brep::p2::is_manifold_solid;

        let line = Curve::from(
            create_line_segment(Vec3::new(-20.0, 0.0, 0.0), Vec3::new(20.0, 0.0, 0.0)).unwrap(),
        );
        let arc = Curve::from(create_arc(Vec3::ZERO, 20.0, 0.0, 180.0).unwrap());
        let curves = [Some(&line), Some(&arc)];

        let mut k = Kernel::default();
        let mut solid = create_taper_extrude(&mut k, &curves, 10.0, -3.0, 3, false).unwrap();
        assert!(is_manifold_solid(&solid).unwrap());
        let store = AttributeStore::default();
        let key_of = |_| ObjectKey(0);
        let attributes = PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        let volume = brep_volume(&k, &mut solid, 1e-6, &attributes).unwrap();
        // pi (20 + t)^2 / 2 + 2 (20 + t) t integrated over the draft
        assert!((volume - 6555.9139).abs() < 1e-2, "volume {volume}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
