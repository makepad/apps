
    use super::*;
    use crate::boolean::api_brep::boolean;
    use crate::geom::a_object::BooleanOperation;
    use crate::kernel::Kernel;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::brep::p1::regions;

    /// The cup and lid of WR-265, with the solid region's list reversed after the Boolean
    /// (which puts the outer shell first) so that the cavity's shell is listed first: for
    /// either operand order, the solid's outer shell is the one mated to the infinite region,
    /// not its list head, and the cavity's outer shell is the solid's other shell.
    #[test]
    fn the_outer_shell_of_a_solid_whose_void_is_listed_first() {
        for lid_first in [false, true] {
            let mut k = Kernel::default();
            let cube = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 100.0, 100.0, 100.0).unwrap();
            let hollow =
                create_box(&mut k, Point3::new(10.0, 10.0, 10.0), 80.0, 80.0, 100.0).unwrap();
            let lid = create_box(&mut k, Point3::new(0.0, 0.0, 90.0), 100.0, 100.0, 10.0).unwrap();
            let cup = boolean(&mut k, cube, hollow, BooleanOperation::Difference)
                .unwrap()
                .result;
            let (a, b) = if lid_first { (lid, cup) } else { (cup, lid) };
            let mut r = boolean(&mut k, a, b, BooleanOperation::Union)
                .unwrap()
                .result;
            let infinite = r.infinite_region().unwrap();
            let all = regions(&r, None).unwrap();
            let solid = *all
                .iter()
                .find(|&&g| r.region(g).unwrap().is_void() == 0)
                .unwrap();
            let cavity = *all
                .iter()
                .find(|&&g| g != infinite && r.region(g).unwrap().is_void() != 0)
                .unwrap();
            r.region_mut(solid).unwrap().shells.reverse();
            let shells = r.region(solid).unwrap().shells.clone();
            assert_eq!(shells.len(), 2, "lid first: {lid_first}");
            for m in mated_shells(&r, shells[0]).unwrap() {
                assert_ne!(r.shell(m).unwrap().region, Some(infinite));
            }
            let outer = outer_shells(&r).unwrap();
            assert_eq!(outer.len(), 2, "lid first: {lid_first}");
            assert!(!outer.contains_key(&infinite));
            // the solid's outer shell: its list's second, the one facing the infinite region
            assert_eq!(
                outer.get(&solid),
                Some(&shells[1]),
                "lid first: {lid_first}"
            );
            for m in mated_shells(&r, shells[1]).unwrap() {
                assert_eq!(r.shell(m).unwrap().region, Some(infinite));
            }
            // the cavity's: the shell mated to the solid's first shell
            let [cavity_shell] = mated_shells(&r, shells[0]).unwrap()[..] else {
                panic!("one shell beyond the cavity's faces")
            };
            assert_eq!(outer.get(&cavity), Some(&cavity_shell));
            assert_eq!(r.shell(cavity_shell).unwrap().region, Some(cavity));
        }
    }

    /// A box: its solid's one shell.
    #[test]
    fn the_outer_shell_of_a_box() {
        let mut k = Kernel::default();
        let r = create_box(&mut k, Point3::new(1.0, 2.0, 3.0), 4.0, 5.0, 6.0).unwrap();
        let infinite = r.infinite_region().unwrap();
        let solid = *regions(&r, None)
            .unwrap()
            .iter()
            .find(|&&g| g != infinite)
            .unwrap();
        let outer = outer_shells(&r).unwrap();
        assert_eq!(outer.len(), 1);
        assert_eq!(outer.get(&solid), r.region(solid).unwrap().shells.first());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
