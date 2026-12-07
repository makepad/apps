
    use super::*;

    #[test]
    fn fits_tilted_axes_and_rejects_ambiguous_fits() {
        let axis = unit(Vec3::X + Vec3::Z).unwrap();
        let perpendicular = unit(Vec3::X - Vec3::Z).unwrap();
        let center = Vec3::new(7.0, -3.0, 2.0);
        let line = [
            center - axis * 4.0,
            center + axis * 4.0,
            center + perpendicular,
            center - perpendicular,
        ];
        let fitted = project(&line, Projection::Line, None, None).unwrap();
        for (actual, expected) in fitted.into_iter().zip([line[0], line[1], center, center]) {
            assert!((actual - expected).length() < 1e-12);
        }
        let plane = [
            center - axis * 4.0,
            center + axis * 4.0,
            center + Vec3::Y * 3.0,
            center - Vec3::Y * 3.0,
            center + perpendicular,
            center - perpendicular,
        ];
        let fitted = project(&plane, Projection::Plane, None, None).unwrap();
        for (actual, expected) in fitted
            .into_iter()
            .zip([plane[0], plane[1], plane[2], plane[3], center, center])
        {
            assert!((actual - expected).length() < 1e-12);
        }
        assert!(project(&line[..2], Projection::Plane, None, None).is_err());
        assert!(project(
            &[
                center - axis,
                center + axis,
                center - perpendicular,
                center + perpendicular
            ],
            Projection::Line,
            None,
            None
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
