
    use super::*;
    use crate::body::{make_box, make_cylinder};
    use crate::boolean::{boolean, BooleanOp};

    /// A plate 60 × 20 × 8 with four through holes of radius 2, one of radius 3 and a boss of
    /// radius 2 standing 5 on its top: the four holes are one group, the bigger hole and the boss
    /// (a boss is no hole) are their own.
    #[test]
    fn a_plate_s_four_like_holes_are_one_group() {
        let mut plate = make_box([0.0, 0.0, 0.0], [60.0, 20.0, 8.0]).unwrap();
        for (x, r) in [
            (6.0, 2.0),
            (16.0, 2.0),
            (26.0, 3.0),
            (36.0, 2.0),
            (46.0, 2.0),
        ] {
            let tool = make_cylinder([x, 10.0, -1.0], r, 10.0).unwrap();
            plate = boolean(plate, tool, BooleanOp::Subtract).unwrap().unwrap();
        }
        let boss = make_cylinder([54.0, 10.0, 8.0], 2.0, 5.0).unwrap();
        plate = boolean(plate, boss, BooleanOp::Union).unwrap().unwrap();
        let (record, _) = plate.to_record().unwrap();
        let groups = like_features(&record).unwrap();
        // Sizes to a micrometre: the boolean's rims sit on the box's faces to rounding.
        let um = |x: f64| (x * 1e3).round() as i64;
        let sizes: Vec<_> = groups
            .iter()
            .map(|g| (g.len(), um(g[0].radius), um(g[0].length), g[0].inward))
            .collect();
        assert_eq!(sizes.len(), 3, "{sizes:?}");
        assert!(sizes.contains(&(4, 2000, 8000, true)), "{sizes:?}");
        assert!(sizes.contains(&(1, 3000, 8000, true)), "{sizes:?}");
        assert!(sizes.contains(&(1, 2000, 5000, false)), "{sizes:?}");
        // Every hole's faces are cylinders of the record, each in one feature only.
        let mut faces: Vec<usize> = groups
            .iter()
            .flatten()
            .flat_map(|f| f.faces.clone())
            .collect();
        let n = faces.len();
        faces.sort_unstable();
        faces.dedup();
        assert_eq!(faces.len(), n);
        assert!(faces
            .iter()
            .all(|f| matches!(record.faces[*f].surface, Surface::Cylinder { .. })));
        // Each feature's rims are circles of its own radius about two centres, one its origin
        // (the kernel's own test checks the levels; ops computes no geometry).
        let at = |p: [f64; 3]| [um(p[0]), um(p[1]), um(p[2])];
        for f in groups.iter().flatten() {
            let mut centres = Vec::new();
            for &e in &f.rims {
                let Curve::Circle { frame, radius } = &record.edges[e].curve else {
                    panic!("rim {e} of {f:?} is not a circle");
                };
                assert_eq!(um(*radius), um(f.radius), "{f:?}");
                centres.push(at(frame.origin));
            }
            centres.sort_unstable();
            centres.dedup();
            assert_eq!(centres.len(), 2, "{f:?}");
            assert!(centres.contains(&at(f.origin)), "{f:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
