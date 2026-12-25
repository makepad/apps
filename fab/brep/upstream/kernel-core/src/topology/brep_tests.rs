
    use super::is_outward_solid;
    use crate::kernel::{Kernel, KernelOptions};
    use crate::math::Vec3;
    use crate::primitive::api_primitives::{create_box, create_plane};
    use crate::topology::face::p1::flip_face_orientation;

    /// The kink codes are the kink checks' labels, and no other check is one: a surface's
    /// internal pole (`SmBSplineSurface` test 2) or a curve that kinks back on itself
    /// (`SmBSplineCurve` tests 9 and 10, a cusp) still fails [`super::solid_allowing_kinks_failure`].
    #[test]
    fn the_kink_codes_are_the_kink_checks_and_no_others() {
        use crate::geom::assert_array::labels::{
            is_kink, label_list, B_SPLINE_CURVE_TYPE, B_SPLINE_SURFACE_TYPE, KINKS, SURFACE_TYPE,
        };
        for &(t, list, test) in KINKS {
            let label = &label_list(t, list)[usize::try_from(test).unwrap()];
            assert!(
                matches!(label.name, "Bad CurveKink" | "Bad Surf Discontinuity"),
                "{t} {list} {test}: {}",
                label.name
            );
        }
        assert_eq!(
            label_list(B_SPLINE_SURFACE_TYPE, 0)[2].name,
            "Bad Internal Pole"
        );
        assert!(!is_kink(B_SPLINE_SURFACE_TYPE, 0, 2));
        assert_eq!(label_list(B_SPLINE_CURVE_TYPE, 0)[9].name, "Bad CurveCusp");
        assert!(!is_kink(B_SPLINE_CURVE_TYPE, 0, 9) && !is_kink(B_SPLINE_CURVE_TYPE, 0, 10));
        assert!(is_kink(SURFACE_TYPE, 0, 4));
    }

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
        // and so for the solid test that allows kinks: a box has none, its flip is no solid
        let mut b = create_box(&mut k, Vec3::ZERO, 20.0, 20.0, 20.0).unwrap();
        assert_eq!(
            super::solid_allowing_kinks_failure(&mut k, &mut b).unwrap(),
            None
        );
        for f in b.face_list().to_vec() {
            flip_face_orientation(&mut b, f).unwrap();
        }
        assert!(super::solid_allowing_kinks_failure(&mut k, &mut b)
            .unwrap()
            .is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
