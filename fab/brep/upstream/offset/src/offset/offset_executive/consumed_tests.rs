
    use super::*;
    use crate::boolean::api_brep::boolean_union;
    use crate::primitive::api_primitives::create_box;

    /// Two 10 x 10 x 6 blocks, 4 apart along x, joined by a bar 4 long and 2 x 2 across
    /// (y 4 to 6, z 2 to 4): a neck narrower than two walls of 1.5 both ways.
    fn heads_and_bar(k: &mut Kernel) -> Brep {
        let a = create_box(k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 6.0).unwrap();
        let b = create_box(k, Point3::new(14.0, 0.0, 0.0), 10.0, 10.0, 6.0).unwrap();
        let bar = create_box(k, Point3::new(10.0, 4.0, 2.0), 4.0, 2.0, 2.0).unwrap();
        let ab = boolean_union(k, a, bar).unwrap();
        boolean_union(k, ab, b).unwrap()
    }

    /// The face of `b` on the plane through `origin` with outward normal `normal`.
    fn face_on(b: &Brep, origin: Point3, normal: Vec3) -> FaceId {
        let p = Plane { origin, normal };
        let found: Vec<FaceId> = bp1::faces(b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| plane(b, f).unwrap().is_some_and(|q| same_plane(p, q)))
            .collect();
        assert_eq!(found.len(), 1, "one face on that plane");
        found[0]
    }

    /// solidcore#3762 (review): the neck is cut out for the cavity only where the openings,
    /// found again on their planes, gain no area. With no opening, the bar is cut out, leaving
    /// the two blocks apart. Opened at the first block's face the bar stands
    /// on (x = 10, a shoulder plane of the neck), the cut would leave the bar's mouth on that
    /// plane and open it too: the neck is left to the plain offset.
    #[test]
    fn a_neck_is_cut_out_only_where_its_openings_gain_no_area() {
        let mut k = Kernel::default();
        let body = heads_and_bar(&mut k);
        let cut = regularize_with(&mut k, &body, &[], 1.5, true).unwrap();
        let (source, open) = cut.expect("the bar is cut out of a closed shell's source");
        assert!(open.is_empty());
        assert_eq!(source.face_list().len(), 12, "two blocks apart");
        let shoulder = face_on(&body, Point3::new(10.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let cut = regularize_with(&mut k, &body, &[shoulder], 1.5, true).unwrap();
        assert!(
            cut.is_none(),
            "an opening on the neck's shoulder plane keeps the neck"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
