
    use super::*;

    #[test]
    fn slab_depths_of_a_slab_on_a_plane_turned_and_leaning() {
        let floor = (Vec3::new(5.0, -3.0, 2.0), Vec3::Z);
        // 2 mm above the plane, 1.5 mm on along its normal, wherever the points lie
        let on = Vec3::new(40.0, 7.0, 4.0);
        assert_eq!(slab_depths(floor, (on, Vec3::Z), 1.5), Some([2.0, 3.5]));
        // turned over, its thickness runs back towards the plane
        assert_eq!(slab_depths(floor, (on, -Vec3::Z), 1.5), Some([2.0, 0.5]));
        assert_eq!(slab_depths(floor, (on, Vec3::X), 1.5), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
