
    use super::*;
    use crate::body::make_box;

    /// Two 10 mm cubes that share the plane y = 10: the tool's bottom face is
    /// back-to-back on the target's top, and the contact is that face's centroid.
    #[test]
    fn a_box_sitting_on_another_has_one_flush_contact() {
        let target = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let tool = make_box([0.0, 10.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let pts = flush_contact_points(&target, &tool).unwrap();
        assert_eq!(pts.len(), 1, "{pts:?}");
        let [x, y, z] = *pts.first().unwrap();
        assert!(
            (x - 5.0).abs() < 1e-6 && (y - 10.0).abs() < 1e-6 && (z - 5.0).abs() < 1e-6,
            "{pts:?}"
        );
    }

    /// Two boxes that already overlap share no back-to-back flush face.
    #[test]
    fn overlapping_boxes_have_no_flush_contact() {
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let b = make_box([5.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let pts = flush_contact_points(&a, &b).unwrap();
        assert!(pts.is_empty(), "{pts:?}");
    }

    /// Certified non-boolean interior disjointness accepts flush contact and rejects overlap.
    #[test]
    fn interiors_disjoint_distinguishes_flush_contact_from_overlap() {
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let flush = make_box([10.0, 0.0, 3e-5], [10.0, 10.0, 10.0]).unwrap();
        let overlap = make_box([9.9, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        assert_eq!(a.interiors_disjoint(&flush).unwrap(), Some(true));
        assert_eq!(a.interiors_disjoint(&overlap).unwrap(), Some(false));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
