
    use super::crosses_between;
    use crate::boolean::apart::finish_side_by_side_tail;
    use crate::boolean::merge::p3::combine_brep;
    use crate::kernel::Kernel;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::brep::validation::crossing::first_crossing;
    use crate::topology::Brep;

    /// The box of side 10 at the origin and the box of side `side` at `at`, put into one body
    /// side by side with no intersection step.
    fn boxes(k: &mut Kernel, at: f64, side: f64) -> Brep {
        let mut a = create_box(k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let b = create_box(k, Vec3::new(at, at, at), side, side, side).unwrap();
        combine_brep(k, &mut a, &b, None, None, true).unwrap();
        finish_side_by_side_tail(k, &mut a).unwrap();
        a
    }

    /// Cut level, and at a slant: one box, and two apart, are sound; two that overlap cross; and
    /// so do one box inside the other, both with their faces outward, which no edge shows: a line
    /// through them enters twice before it leaves.
    #[test]
    fn solids_through_each_other_are_told_by_their_slices() {
        let mut k = Kernel::default();
        let level = [(Vec3::ZERO, Vec3::Z), (Vec3::new(0.0, 0.0, 10.0), Vec3::Z)];
        let slant = [
            (Vec3::ZERO, Vec3::Z),
            (Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.3, 0.1, -1.0)),
        ];
        let one = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let apart = boxes(&mut k, 20.0, 10.0);
        let over = boxes(&mut k, 5.0, 10.0);
        let within = boxes(&mut k, 3.0, 4.0);
        assert_eq!(first_crossing(&k, &within).unwrap(), None);
        for planes in [level, slant] {
            assert!(!crosses_between(&k, &one, &planes, 5).unwrap());
            assert!(!crosses_between(&k, &apart, &planes, 5).unwrap());
            assert!(crosses_between(&k, &over, &planes, 5).unwrap());
            assert!(crosses_between(&k, &within, &planes, 5).unwrap());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
