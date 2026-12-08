
    use super::*;
    use crate::primitive::api_primitives::create_box;

    #[test]
    fn a_boundary_probe_is_not_proved_outside() -> Result<()> {
        let mut kernel = Kernel::default();
        let mut target = create_box(&mut kernel, Point3::ZERO, 10.0, 10.0, 10.0)?;
        assert_eq!(
            material_location(&kernel, &mut target, Point3::new(5.0, 5.0, 5.0))?,
            MaterialLocation::Inside
        );
        assert_eq!(
            material_location(&kernel, &mut target, Point3::new(10.0, 5.0, 5.0))?,
            MaterialLocation::Boundary
        );
        assert_eq!(
            material_location(&kernel, &mut target, Point3::new(11.0, 5.0, 5.0))?,
            MaterialLocation::Outside
        );
        let region = target
            .regions()
            .ids()
            .find(|&r| Some(r) != target.infinite_region())
            .expect("finite region of the box");
        target
            .region_mut(region)?
            .set_is_void(crate::error::SM_UNSURE);
        assert_eq!(
            material_location(&kernel, &mut target, Point3::new(5.0, 5.0, 5.0))?,
            MaterialLocation::Unknown
        );
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
