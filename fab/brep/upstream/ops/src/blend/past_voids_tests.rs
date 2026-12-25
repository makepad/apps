
    use super::super::edge_point;
    use super::{blend_past_voids, void_solids, void_tool};
    use crate::blend::{Blend, BlendOptions};
    use crate::cancel::{self, CancelToken};
    use crate::fuel::{self, Fuel};
    use crate::session::with_body;
    use crate::{make_box, make_sphere, Body, BooleanOp, Error};
    use solidcore::geom::attribute::{ids, Attribute, AttributeHandlers, Behavior};
    use solidcore::EntityRef;

    /// A box 10 x 10 x 10 less a ball of radius 2 at its middle: one void.
    fn voided() -> Body {
        let b = make_box([0.0; 3], [10.0; 3]).unwrap();
        let ball = make_sphere([5.0; 3], 2.0).unwrap();
        crate::boolean::boolean(b, ball, BooleanOp::Subtract)
            .unwrap()
            .unwrap()
    }

    /// tangency-labs/solidcraft#34856 review: the void's solid read back is the ball (its
    /// volume 32 pi / 3); a cancel or the session's fuel running out while it is read back is
    /// passed up as it is, never taken for a refusal that would give the blend's refusal back;
    /// a record that is refused is `None`.
    #[test]
    fn a_void_tool_stopped_while_read_back_is_a_stop() {
        let (record, _) = voided().to_record().unwrap();
        let voids = void_solids(&record);
        let [v] = voids.as_slice() else {
            panic!("{} voids", voids.len());
        };
        let (tool, _) = void_tool(&v.record).unwrap().unwrap();
        let want = 32.0 * std::f64::consts::PI / 3.0;
        assert!((tool.volume(1e-10).unwrap() - want).abs() < 1e-6);
        let token = CancelToken::new();
        token.cancel();
        assert!(matches!(
            cancel::within(&token, || void_tool(&v.record)),
            Err(Error::Cancelled)
        ));
        assert!(matches!(
            fuel::within(Fuel::Limit(1), || void_tool(&v.record)),
            Err(Error::OutOfFuel { .. })
        ));
        let mut broken = v.record.clone();
        broken.vertices.clear();
        assert!(matches!(void_tool(&broken), Ok(None)));
    }

    /// tangency-labs/solidcraft#34856 review: a void that holds material (a ball floating in the
    /// hollow, a second shell of the void's region) gives no void solids at all, so the retry
    /// is not made; the void alone gives its one.
    #[test]
    fn a_void_holding_material_gives_no_void_solids() {
        let b = voided();
        let (record, _) = b.to_record().unwrap();
        assert_eq!(void_solids(&record).len(), 1);
        let island = make_sphere([5.0; 3], 1.0).unwrap();
        let b = crate::boolean::boolean(b, island, BooleanOp::Union)
            .unwrap()
            .unwrap();
        let (record, _) = b.to_record().unwrap();
        assert!(record.regions.iter().any(|r| r.void && r.shells.len() == 2));
        assert!(void_solids(&record).is_empty());
    }
    /// The mark an application puts on an entity, as SolidCraft's names are.
    #[derive(Debug, Clone, PartialEq)]
    struct Named(EntityRef);

    impl AttributeHandlers for Named {}

    /// tangency-labs/solidcraft#34856 review: a block 40 x 20 x 20 with two hollows, a box
    /// [30, 38] x [2, 18] x [10, 18] and a cube of 4 at [5, 9]^3, its top edge at x = 40 rounded 7,
    /// so the round reaches into the first hollow only. Every wall of both hollows is still
    /// there and carries the attribute it had (six and six), as do the hollows' edges that the
    /// round leaves; the first hollow's top and side, which the round cuts, too.
    #[test]
    fn a_void_s_walls_keep_their_attributes() {
        const NAME: u64 = ids::USER_1 + 40;
        let b = make_box([0.0; 3], [40.0, 20.0, 20.0]).unwrap();
        let cut = |b, corner, size| {
            let t = make_box(corner, size).unwrap();
            crate::boolean::boolean(b, t, BooleanOp::Subtract)
                .unwrap()
                .unwrap()
        };
        let b = cut(b, [30.0, 2.0, 10.0], [8.0, 16.0, 8.0]);
        let b = cut(b, [5.0; 3], [4.0; 3]);
        let named = |b: &Body| {
            with_body("a test's names", b, |_, b| {
                let mut out = Vec::new();
                let faces = b.face_list().to_vec().into_iter().map(EntityRef::Face);
                let edges = b.edge_list().to_vec().into_iter().map(EntityRef::Edge);
                for e in faces.chain(edges) {
                    for (_, a) in b.entity_attributes(e) {
                        if a.attribute_id() == NAME {
                            let name = a.application_value::<Named>().unwrap().0;
                            out.push((matches!(e, EntityRef::Face(_)), name));
                        }
                    }
                }
                Ok(Ok::<_, Error>(out))
            })
            .unwrap()
            .unwrap()
        };
        with_body("a test's names", &b, |_, b| {
            let faces = b.face_list().to_vec().into_iter().map(EntityRef::Face);
            let edges = b.edge_list().to_vec().into_iter().map(EntityRef::Edge);
            for e in faces.chain(edges).collect::<Vec<_>>() {
                b.add_attribute(e, Attribute::application(NAME, Behavior::Copy, Named(e)))?;
            }
            Ok(Ok::<_, Error>(()))
        })
        .unwrap()
        .unwrap();
        let before = named(&b);
        assert_eq!(before.iter().filter(|(face, _)| *face).count(), 18);
        let (record, order) = b.to_record().unwrap();
        let voids = void_solids(&record);
        assert_eq!(voids.len(), 2);
        let walls: Vec<EntityRef> = voids
            .iter()
            .flat_map(|v| v.faces.iter().map(|&f| EntityRef::Face(order.faces[f])))
            .collect();
        assert_eq!(walls.len(), 12);
        let edge = with_body("a test's edge", &b, |k, b| {
            for (i, e) in b.edge_list().to_vec().into_iter().enumerate() {
                if edge_point(k, b, e)?
                    .is_some_and(|p| p[0] > 39.9 && p[2] > 19.9 && p[1] > 0.1 && p[1] < 19.9)
                {
                    return Ok(Ok::<_, Error>(i));
                }
            }
            panic!("no edge there")
        })
        .unwrap()
        .unwrap();
        blend_past_voids(
            &b,
            None,
            Blend::Round,
            &[edge],
            &[7.0],
            BlendOptions::default(),
        )
        .unwrap()
        .unwrap();
        let after = named(&b);
        for w in &walls {
            assert!(
                after.contains(&(true, *w)),
                "{w:?} lost its name: {after:?}"
            );
        }
        // the small hollow's twelve edges, and the first one's but the one the round took
        let lost: Vec<_> = before
            .iter()
            .filter(|(face, e)| {
                !face
                    && !after.contains(&(false, *e))
                    && voids.iter().any(|v| {
                        v.edges
                            .iter()
                            .any(|&i| EntityRef::Edge(order.edges[i]) == *e)
                    })
            })
            .collect();
        assert_eq!(lost.len(), 1, "{lost:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
