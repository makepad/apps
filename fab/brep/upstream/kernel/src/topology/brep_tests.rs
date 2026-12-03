
    use super::is_outward_solid;
    use crate::kernel::{Kernel, KernelOptions};
    use crate::math::Vec3;
    use crate::primitive::api_primitives::{create_box, create_plane};
    use crate::topology::face::p1::flip_face_orientation;

    /// A box faces out; the same box with every face flipped (still manifold, its volume still
    /// positive) does not, nor does a sheet.
    #[test]
    fn a_box_faces_out_and_its_flip_does_not() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_box(&mut k, Vec3::ZERO, 20.0, 20.0, 20.0).unwrap();
        assert!(is_outward_solid(&mut k, &mut b).unwrap());
        for f in b.face_list().to_vec() {
            flip_face_orientation(&mut b, f).unwrap();
        }
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        assert!(!is_outward_solid(&mut k, &mut b).unwrap());
        let mut sheet = create_plane(&mut k, Vec3::ZERO, 1.0, 1.0).unwrap();
        assert!(!is_outward_solid(&mut k, &mut sheet).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
