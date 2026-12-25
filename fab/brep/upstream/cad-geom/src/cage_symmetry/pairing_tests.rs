
    use super::*;

    /// Once the limit is reached the search stops with its own answer, not with "no such layout".
    #[test]
    fn the_work_limit_has_its_own_answer() {
        // A strip of eight quads along x, from -4 to 4.
        let points: Vec<Vec3> = (0..18)
            .map(|i| Vec3::new(f64::from(i / 2) - 4.0, f64::from(i % 2), 0.0))
            .collect();
        let faces: Vec<Vec<usize>> = (0..8)
            .map(|k| 2 * k)
            .map(|k| vec![k, k + 2, k + 3, k + 1])
            .collect();
        let cage = Cage {
            points: &points,
            faces: &faces,
        };
        let map = SymmetryMap::Mirror(MirrorPlane::new(Vec3::X, 0.0).unwrap());
        assert_eq!(
            pair(cage, &map, &mut Work(Some(50))).unwrap_err(),
            Unpaired::Work
        );
        assert!(pair(cage, &map, &mut Work(Some(100_000))).is_ok());
    }

    /// A closed 4 by 4 grid turned by quarters about its control (0, 0). Controls (2, 0) and (0, 2)
    /// change places, so they return after two quarters. The others lie a quarter turn apart.
    #[test]
    fn groups_that_close_early_are_refused() {
        let id = |i: i32, j: i32| (4 * i.rem_euclid(4) + j.rem_euclid(4)) as usize;
        let quarter = |p: Vec3| Vec3::new(-p.y, p.x, p.z);
        let mut points = vec![Vec3::ZERO; 16];
        points[id(0, 0)] = Vec3::Z * -5.0;
        points[id(2, 2)] = Vec3::Z * 10.0;
        points[id(2, 0)] = Vec3::new(1.0, 0.0, 5.0);
        points[id(0, 2)] = Vec3::new(-1.0, 0.0, 5.0);
        for (i, j, p) in [
            (1, 0, Vec3::X * 10.0),
            (1, 1, Vec3::new(10.0, 10.0, 0.0)),
            (2, 1, Vec3::new(30.0, 0.0, 5.0)),
        ] {
            points[id(i, j)] = p;
            points[id(-j, i)] = quarter(p);
            points[id(-i, -j)] = quarter(quarter(p));
            points[id(j, -i)] = quarter(quarter(quarter(p)));
        }
        let cells = (0..4).flat_map(|i| (0..4).map(move |j| (i, j)));
        let faces: Vec<Vec<usize>> = cells
            .map(|(i, j)| vec![id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)])
            .collect();
        let cage = Cage {
            points: &points,
            faces: &faces,
        };
        let map = SymmetryMap::Circular(CircularAxis::new(Vec3::ZERO, Vec3::Z, 4).unwrap());
        // The grid's own shifts have four steps, so it is where the controls lie that refuses it.
        assert!(matches!(
            pair(cage, &map, &mut Work::new()),
            Err(Unpaired::Places)
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
