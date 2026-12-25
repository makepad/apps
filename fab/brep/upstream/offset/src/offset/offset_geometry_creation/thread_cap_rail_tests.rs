
    use super::*;
    use crate::curve::ellipse::EllipseOptions;

    #[test]
    fn terminal_circle_moves_only_along_its_axis_within_the_contact_zone() {
        let arc = Ellipse::new_circle(
            &Kernel::default(),
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 360.0),
            3.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        let start = (Vec3::ZERO, Vec3::Z, 3.0);
        let tolerance = 1.0 / 1024.0;
        let zone = tolerance / 128.0;
        for axial in [0.0, -0.10, 0.15] {
            let shift = Vec3::Z * axial;
            assert_eq!(
                axial_shift(&arc, start, (shift, Vec3::Z, 3.0), tolerance),
                Some(shift)
            );
            for (error, fits) in [(zone / 2.0, true), (zone, true), (zone * 2.0, false)] {
                let displaced = shift + Vec3::X * error;
                assert_eq!(
                    axial_shift(&arc, start, (displaced, Vec3::Z, 3.0), tolerance).is_some(),
                    fits
                );
                assert_eq!(
                    axial_shift(&arc, start, (shift, Vec3::Z, 3.0 + error), tolerance).is_some(),
                    fits
                );
            }
            assert!(axial_shift(&arc, start, (shift, Vec3::Z, 2.7), tolerance).is_none());
            assert!(axial_shift(&arc, start, (shift, Vec3::X, 3.0), tolerance).is_none());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
