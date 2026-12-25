
    use super::*;
    use crate::body::make_box;

    /// Whether the joined boxes (lower corner, size) are symmetric in the plane square to each
    /// axis through `centre`, and how many mirrored copies each answer took.
    fn planes(boxes: &[([f64; 3], [f64; 3])], centre: [f64; 3]) -> [(bool, usize); 3] {
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|normal| {
            let parts = boxes
                .iter()
                .map(|&(o, s)| make_box(o, s).unwrap())
                .collect();
            let mut images = 0;
            let symmetric = decide(parts, centre, normal, &mut images).unwrap();
            (symmetric, images)
        })
    }

    #[test]
    fn a_plane_that_takes_a_vertex_off_the_body_costs_no_mirrored_copy() {
        // A base x 0..40, y 0..30, z 0..5, and on it a post x 0..5, y 0..10, z 5..35: the box is
        // x 0..40, y 0..30, z 0..35, so its mid-planes are x = 20, y = 15, z = 17.5. The post's
        // corner (0, 0, 35) goes to (40, 0, 35) in the first, 30 above the base, and to
        // (0, 30, 35) in the second, 20 beside the post; the base's corner (40, 0, 5) goes to
        // (40, 0, 30) in the third, 25 above the base. No plane needs a copy.
        let step = [
            ([0.0, 0.0, 0.0], [40.0, 30.0, 5.0]),
            ([0.0, 0.0, 5.0], [5.0, 10.0, 30.0]),
        ];
        assert_eq!(planes(&step, [20.0, 15.0, 17.5]), [(false, 0); 3]);
    }

    #[test]
    fn a_part_with_two_symmetry_planes_is_found_as_before() {
        // The same base with the post in the middle, x 17.5..22.5, y 10..20: symmetric in
        // x = 20 and y = 15, not in z = 17.5.
        let boss = [
            ([0.0, 0.0, 0.0], [40.0, 30.0, 5.0]),
            ([17.5, 10.0, 5.0], [5.0, 10.0, 30.0]),
        ];
        assert_eq!(
            planes(&boss, [20.0, 15.0, 17.5]),
            [(true, 1), (true, 1), (false, 0)]
        );
    }

    #[test]
    fn a_part_that_is_only_nearly_symmetric_is_still_refused() {
        // The post 0.01 off the middle in x, x 17.51..22.51: its corner (22.51, 10, 35) goes to
        // (17.49, 10, 35), 0.02 from the post. That is too near for the filter to rule x = 20
        // out, so the difference refuses it, on one copy; y = 15 still holds.
        let boss = [
            ([0.0, 0.0, 0.0], [40.0, 30.0, 5.0]),
            ([17.51, 10.0, 5.0], [5.0, 10.0, 30.0]),
        ];
        let [x, y, _] = planes(&boss, [20.0, 15.0, 17.5]);
        assert_eq!(x, (false, 1));
        assert_eq!(y, (true, 1));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
