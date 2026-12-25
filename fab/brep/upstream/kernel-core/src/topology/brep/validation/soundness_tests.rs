
    use super::empty_parameters;
    use crate::error::offset::Unsoundness;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::extent2d::Extent2d;
    use crate::kernel::Kernel;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::face::p2 as face2;
    use crate::Point3;

    /// A 10 mm box built by the kernel: every face and edge has its extent.
    fn unit_box() -> crate::topology::Brep {
        let mut k = Kernel::default();
        create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap()
    }

    /// solidcraft#35746/#35926: the shell's final gate passes a sound box, names a face whose
    /// domain has shrunk to a point (by its surface's kind) and an edge whose interval is empty.
    #[test]
    fn empty_parameters_names_a_face_of_no_area_and_an_edge_without_interval() {
        let b = unit_box();
        assert_eq!(empty_parameters(&b).unwrap(), None);

        let mut b = unit_box();
        let f = crate::topology::brep::p1::faces(&b, None).unwrap()[0];
        let d = face2::uv_domain(&b, f).unwrap();
        let point = Extent2d::from_bounds(d.u_min(), d.v_min(), d.u_min(), d.v_min());
        face2::set_uv_domain(&mut b, f, &point).unwrap();
        assert_eq!(
            empty_parameters(&b).unwrap(),
            Some(Unsoundness::FaceWithoutArea { surface: "plane" })
        );

        let mut b = unit_box();
        let e = crate::topology::brep::p1::edges(&b, None).unwrap()[0];
        let i = crate::topology::edge::interval(&b, e).unwrap();
        crate::topology::edge::set_interval(&mut b, e, &Extent1d::from_min_max(i.min(), i.min()))
            .unwrap();
        assert_eq!(
            empty_parameters(&b).unwrap(),
            Some(Unsoundness::EdgeWithoutInterval)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
