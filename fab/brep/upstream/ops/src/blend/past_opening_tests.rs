
    use super::*;
    use crate::boolean::boolean;
    use solidcore::blend::past_opening::runs_on_through;

    /// The foot of an upright 10 x 10 x 5 block standing on a 20 x 20 x 2 plate, two of its
    /// edges picked as an L. At their common vertex V = (5, 5, 2) three faces meet, the plate's
    /// top and the block's two walls, but there is no opening: the chain turns there from one
    /// wall to the other. Only a vertex where the chain runs on between the same two faces, the
    /// third face an opening's wall (T-7369), is planned like an end: V is not, and no plan ends
    /// there.
    #[test]
    #[allow(clippy::disallowed_methods)] // the test's own point matching, not ops geometry
    fn an_l_turn_of_a_wall_foot_is_not_planned_as_an_opening() {
        crate::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied())
            .unwrap();
        let plate = crate::make_box([0.0; 3], [20.0, 20.0, 2.0]).unwrap();
        let upright = crate::make_box([5.0, 5.0, 2.0], [10.0, 10.0, 5.0]).unwrap();
        let body = boolean(plate, upright, BooleanOp::Union).unwrap().unwrap();
        let ends = with_body("an_l_turn", &body, |k, b| {
            let near = |p: Vec3, q: [f64; 3]| p.distance(Vec3::new(q[0], q[1], q[2])) < 1e-9;
            let (v, x, y) = ([5.0, 5.0, 2.0], [15.0, 5.0, 2.0], [5.0, 15.0, 2.0]);
            let mut chain = Vec::new();
            let mut turn = None;
            for e in b.edge_list().to_vec() {
                let (Some(s), Some(t)) = (
                    solidcore::topology::edge::start_vertex(b, e)?,
                    solidcore::topology::edge::end_vertex(b, e)?,
                ) else {
                    continue;
                };
                let (p, q) = (b.vertex(s)?.point, b.vertex(t)?.point);
                let along = |a: [f64; 3], c: [f64; 3]| {
                    (near(p, a) && near(q, c)) || (near(p, c) && near(q, a))
                };
                if along(v, x) || along(v, y) {
                    chain.push(e);
                    turn = Some(if near(p, v) { s } else { t });
                }
            }
            assert_eq!(chain.len(), 2);
            let turn = turn.unwrap();
            assert_eq!(solidcore::topology::vertex::faces(b, turn)?.len(), 3);
            assert!(
                !runs_on_through(b, turn, &chain)?,
                "the L's turn read as a run-on"
            );
            let plans = plan(k, b, &chain, 1.0)?.unwrap_or_default();
            Ok(vec![plans
                .iter()
                .map(|p| [p.end.x, p.end.y, p.end.z])
                .collect::<Vec<[f64; 3]>>()])
        })
        .unwrap();
        for end in &ends[0] {
            let at_v = Vec3::new(end[0], end[1], end[2]).distance(Vec3::new(5.0, 5.0, 2.0)) < 1e-6;
            assert!(!at_v, "a plan ends at the L's turn: {ends:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
