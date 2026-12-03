
    use super::*;
    use crate::primitive::api_primitives::create_box;

    /// A slab through `origin` along the normal `x × y`, between levels -10 and 0.
    fn slab(origin: Point3, x: Vec3, y: Vec3) -> BackingSlab {
        BackingSlab {
            origin,
            x,
            y,
            rect: [[-50.0, -50.0], [50.0, -50.0], [50.0, 50.0], [-50.0, 50.0]],
            levels: [-10.0, 0.0],
            shift: x.cross(y) * 10.0,
        }
    }

    #[test]
    fn a_box_is_a_prism_along_its_edges_and_not_askew() -> Result<()> {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;
        // along z: four walls straight, the top and bottom at the slab's two levels
        let along_z = slab(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        assert!(slab_is_prism(&k, &b, &along_z)?);
        // tilted between x and z: the walls stray across it, the caps are not square to it
        let h = 0.5_f64.sqrt();
        let askew = slab(
            Point3::new(10.0, 0.0, 10.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-h, 0.0, h),
        );
        assert!(!slab_is_prism(&k, &b, &askew)?);
        // along z, but levels that miss the box's top and bottom: not this slab's prism
        let shifted = slab(
            Point3::new(0.0, 0.0, 12.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        assert!(!slab_is_prism(&k, &b, &shifted)?);
        Ok(())
    }

    /// A box turned about x so that its top edge leans `lean` across z.
    fn leaning_box(k: &mut Kernel, lean: f64) -> Result<Brep> {
        use crate::topology::proto_topology::p1::api_transform::{api_rotate, TransformObject};
        let mut b = create_box(k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;
        let degrees = det::asin(lean / 10.0).to_degrees();
        let (o, x) = (Point3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        api_rotate(k, Some(TransformObject::Brep(&mut b)), o, x, degrees)?;
        Ok(b)
    }

    #[test]
    fn a_leaning_box_is_a_prism_only_within_its_own_tolerance() -> Result<()> {
        let mut k = Kernel::default();
        let along_z = slab(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let upright = leaning_box(&mut k, 0.0)?;
        let zone = brep_zone_tol_3d(&k, &upright, SmallTopoType::default());
        assert!(zone > 0.0 && zone < 1e-3, "{zone}");
        // leaning a thousandth of its tolerance: its walls moved along z still meet within it
        let slight = leaning_box(&mut k, zone * 1e-3)?;
        assert!(slab_is_prism(&k, &slight, &along_z)?);
        // leaning fifty times its tolerance: its walls moved past the face by the slab's
        // depth would open a gap wider than the tolerance the part keeps
        let leaning = leaning_box(&mut k, zone * 50.0)?;
        assert!(!slab_is_prism(&k, &leaning, &along_z)?);
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
