
    use super::*;
    use crate::{make_box, make_cylinder};

    /// A body with its record's face and edge counts, and its order.
    fn made(body: &Body) -> (Order, usize, usize) {
        let (record, order) = body.to_record().unwrap();
        (order, record.faces.len(), record.edges.len())
    }

    fn on(target: &Body, part: &Body, edge: usize, face: usize) -> bool {
        let (order, ..) = made(target);
        let (part_order, ..) = made(part);
        edges_lie_on_face(target, &order, face, part, &part_order, &[edge], 1.0e-6).unwrap()
    }

    #[test]
    fn every_edge_of_a_cylinder_lies_on_a_face_of_it_and_the_circles_on_two() {
        // the circles are where a plane meets the cylinder: intersection edges
        let body = make_cylinder([0.0; 3], 5.0, 12.0).unwrap();
        let (_, faces, edges) = made(&body);
        let mut circles = 0;
        for e in 0..edges {
            let held = (0..faces).filter(|f| on(&body, &body, e, *f)).count();
            assert!(held >= 1, "edge {e} lies on no face");
            circles += usize::from(held == 2);
        }
        assert_eq!(circles, 2, "the two circles");
    }

    #[test]
    fn an_edge_of_another_body_is_on_none_of_a_boxes_faces() {
        let cylinder = make_cylinder([100.0, 0.0, 0.0], 5.0, 12.0).unwrap();
        let boxed = make_box([0.0; 3], [10.0, 20.0, 30.0]).unwrap();
        let (_, faces, _) = made(&boxed);
        let (_, _, edges) = made(&cylinder);
        for e in 0..edges {
            assert_eq!(
                (0..faces).filter(|f| on(&boxed, &cylinder, e, *f)).count(),
                0
            );
        }
    }

    #[test]
    fn no_edges_are_on_every_face_and_bad_input_is_refused() {
        let body = make_box([0.0; 3], [10.0, 20.0, 30.0]).unwrap();
        let (order, faces, edges) = made(&body);
        assert!(edges_lie_on_face(&body, &order, 0, &body, &order, &[], 1.0e-6).unwrap());
        assert_eq!(
            edges_lie_on_face(&body, &order, faces, &body, &order, &[], 1.0e-6),
            Err(Error::Argument)
        );
        assert_eq!(
            edges_lie_on_face(&body, &order, 0, &body, &order, &[edges], 1.0e-6),
            Err(Error::Argument)
        );
        assert_eq!(
            edges_lie_on_face(&body, &order, 0, &body, &order, &[0], 0.0),
            Err(Error::Argument)
        );
    }

    #[test]
    fn a_part_is_kept_dropped_or_reaching_past_by_its_caps_and_section() {
        let body = make_box([0.0; 3], [10.0, 20.0, 30.0]).unwrap();
        let (order, faces, _) = made(&body);
        // an edge of the box lying on some face stands for the section; edge 0 of the box
        let on_face = (0..faces).find(|f| on(&body, &body, 0, *f)).unwrap();
        let other = (0..faces).find(|f| !on(&body, &body, 0, *f)).unwrap();
        let cut = PrismCut {
            origin: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            start: 0.0,
            far: 100.0,
            cap_tolerance: 1.0e-6,
            section_tolerance: 1.0e-6,
        };
        let cap = |z: f64| PlanarFace {
            origin: [1.0, 1.0, z],
            normal: [0.0, 0.0, 1.0],
        };
        let judge = |face: usize, planar: &[PlanarFace]| {
            prism_part(&body, &order, face, &body, &order, planar, &[0], &cut).unwrap()
        };
        assert_eq!(judge(on_face, &[cap(0.0)]), PrismPart::Kept);
        assert_eq!(
            judge(on_face, &[cap(5.0)]),
            PrismPart::Dropped,
            "no start cap"
        );
        assert_eq!(
            judge(on_face, &[cap(0.0), cap(100.0)]),
            PrismPart::ReachesPast,
            "the far cap is there"
        );
        assert_eq!(
            judge(other, &[cap(0.0)]),
            PrismPart::ReachesPast,
            "the section is off the face"
        );
        assert_eq!(
            prism_part(
                &body,
                &order,
                on_face,
                &body,
                &order,
                &[cap(0.0)],
                &[],
                &cut
            )
            .unwrap(),
            PrismPart::ReachesPast,
            "an empty section shows nothing at the face"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
