
    use super::{open_direction, Bound};
    use crate::math::det::{cos, sin};
    use crate::math::Vec3;

    fn plane(x: f64, y: f64, z: f64) -> Bound {
        Bound::Plane {
            n: Vec3::new(x, y, z),
        }
    }

    #[test]
    fn a_box_boss_closes_and_opens_where_a_side_or_its_top_is_missing() {
        // The boss's faces and its base, the base seen from the boss (pointing down).
        let all = [
            plane(1.0, 0.0, 0.0),
            plane(-1.0, 0.0, 0.0),
            plane(0.0, 1.0, 0.0),
            plane(0.0, -1.0, 0.0),
            plane(0.0, 0.0, 1.0),
            plane(0.0, 0.0, -1.0),
        ];
        assert_eq!(open_direction(&all, 1e-9), None);
        for k in 0..5 {
            let short: Vec<Bound> = all
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != k)
                .map(|(_, b)| *b)
                .collect();
            let d = open_direction(&short, 1e-9).unwrap_or_else(|| panic!("{k}"));
            let Bound::Plane { n } = all[k] else {
                unreachable!()
            };
            assert!(n.dot(d) > 0.5, "{k}: {d:?}");
        }
    }

    #[test]
    fn a_tetra_short_of_a_face_is_open_and_whole_is_closed() {
        let sides = [
            plane(0.0, -2.0, 1.0),
            plane(2.0, 1.0, 1.0),
            plane(-2.0, 1.0, 1.0),
            plane(0.0, 0.0, -1.0),
        ];
        assert_eq!(open_direction(&sides, 1e-9), None);
        assert!(open_direction(&sides[1..], 1e-9).is_some());
    }

    #[test]
    fn a_pin_is_open_without_its_wall_or_its_top_and_a_dome_closes() {
        let (wall, top, base) = (
            Bound::Axis {
                a: Vec3::new(0.0, 0.0, 1.0),
            },
            plane(0.0, 0.0, 1.0),
            plane(0.0, 0.0, -1.0),
        );
        assert_eq!(open_direction(&[wall, top, base], 1e-9), None);
        assert_eq!(
            open_direction(&[wall, base], 1e-9),
            Some(Vec3::new(0.0, 0.0, 1.0))
        );
        assert!(open_direction(&[top, base], 1e-9).is_some_and(|d| d.z.abs() < 1e-9));
        assert_eq!(open_direction(&[Bound::Closed, base], 1e-9), None);
    }

    #[test]
    fn a_hex_prism_short_of_a_side_still_closes_and_short_of_two_opens() {
        // Its two sides beside the missing one lean over the gap: the rest closes round (the
        // plain heal makes it a pentagon).
        let h = 3f64.sqrt() / 2.0;
        let mut sides = vec![
            plane(1.0, 0.0, 0.0),
            plane(0.5, h, 0.0),
            plane(-0.5, h, 0.0),
            plane(-1.0, 0.0, 0.0),
            plane(-0.5, -h, 0.0),
            plane(0.5, -h, 0.0),
            plane(0.0, 0.0, 1.0),
            plane(0.0, 0.0, -1.0),
        ];
        assert_eq!(open_direction(&sides, 1e-9), None);
        sides.remove(0);
        assert_eq!(open_direction(&sides, 1e-9), None);
        sides.remove(0);
        assert!(open_direction(&sides, 1e-9).is_some());
    }

    /// A boss whose faces are cut into thousands of coplanar facets has few distinct normals:
    /// the answer is the box's, and it comes at once.
    #[test]
    fn a_boss_of_many_coplanar_facets_is_as_quick_as_a_box() {
        let faces = [
            plane(1.0, 0.0, 0.0),
            plane(-1.0, 0.0, 0.0),
            plane(0.0, 1.0, 0.0),
            plane(0.0, -1.0, 0.0),
            plane(0.0, 0.0, 1.0),
            plane(0.0, 0.0, -1.0),
        ];
        let many = |skip: Option<usize>| -> Vec<Bound> {
            faces
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != skip)
                .flat_map(|(_, b)| std::iter::repeat_n(*b, 300))
                .collect()
        };
        let start = std::time::Instant::now();
        assert_eq!(open_direction(&many(None), 1e-9), None);
        assert!(open_direction(&many(Some(4)), 1e-9).is_some_and(|d| d.z > 0.5));
        assert!(start.elapsed().as_secs_f64() < 1.0, "{:?}", start.elapsed());
    }

    /// A round boss of a thousand sides short of its top is open upward however many different
    /// faces it has; one of over 128 sides with its top still closes round.
    #[test]
    fn a_boss_of_a_thousand_distinct_faces_still_gets_its_open_direction() {
        let sides = |n: usize| -> Vec<Bound> {
            (0..n)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n as f64;
                    plane(cos(t), sin(t), 0.0)
                })
                .chain([plane(0.0, 0.0, -1.0)])
                .collect()
        };
        assert!(open_direction(&sides(24), 1e-9).is_some());
        assert!(open_direction(&sides(1000), 1e-9).is_some_and(|d| d.z > 0.5));
        let mut closed = sides(200);
        closed.push(plane(0.0, 0.0, 1.0));
        assert_eq!(open_direction(&closed, 1e-9), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
