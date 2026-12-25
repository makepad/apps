
    use solidcore::blend::band_islands::islands_in_band;

    use super::{round_over, AFTER_SEARCH_COPY};
    use crate::blend::{Blend, BlendOptions, Blended};
    use crate::{Body, BooleanOp, Error, PointClass};

    /// An edit between the copy the bosses are searched on and the one the round is made on is
    /// not undone by what is given back from the first: the round is refused for it, before it
    /// is made. A step's foot with a boss 0.6 high beside it, inside the band of a round of 3.
    #[test]
    fn an_edit_after_the_search_copy_refuses_the_round() {
        let join = |a: Body, b: Body| {
            crate::boolean::boolean(a, b, BooleanOp::Union)
                .unwrap()
                .unwrap()
        };
        let step = join(
            crate::make_box([0.0; 3], [40.0, 30.0, 20.0]).unwrap(),
            crate::make_box([0.0, 0.0, 20.0], [40.0, 10.0, 10.0]).unwrap(),
        );
        let b = join(
            step,
            crate::make_cylinder([20.0, 11.0, 20.0], 0.5, 0.6).unwrap(),
        );
        let foot = crate::pick::edges(&b, &[[5.0, 10.0, 20.0]], 1e-6)
            .unwrap()
            .unwrap()[0];
        // (a round that changes nothing: what is tested comes before it)
        let round = |b: &Body| {
            round_over(
                b,
                None,
                Blend::Round,
                &[foot],
                &[3.0],
                BlendOptions::default(),
                |_, _| Ok(Blended::default()),
            )
        };
        assert_eq!(
            round(&b),
            Ok(Some(Blended::default())),
            "the boss is watched"
        );
        AFTER_SEARCH_COPY.with(|c| {
            c.set(Some(|b| {
                crate::session::with_body("the other edit", b, |_, _| Ok(())).unwrap();
            }));
        });
        let before = b.edits_now();
        assert_eq!(round(&b), Err(Error::ChangedMeanwhile));
        assert_eq!(b.edits_now(), before + 1, "only the other edit was kept");
    }

    /// A cylinder of radius 20 and height 10 with a ring groove round its axis, between radii
    /// `inner` and `outer`, 2 deep: the groove's rim reaches into the band of a round of 3 on
    /// the top rim (in to radius 17), and its middle is on the axis, inside the pillar the
    /// groove rings.
    fn grooved(inner: f64, outer: f64) -> Body {
        let cut = |a: Body, b: Body| {
            crate::boolean::boolean(a, b, BooleanOp::Subtract)
                .unwrap()
                .unwrap()
        };
        let ring = cut(
            crate::make_cylinder([0.0, 0.0, 8.0], outer, 5.0).unwrap(),
            crate::make_cylinder([0.0, 0.0, 7.0], inner, 7.0).unwrap(),
        );
        cut(crate::make_cylinder([0.0; 3], 20.0, 10.0).unwrap(), ring)
    }

    /// A ring groove's probe is in the groove, read as a hole: from the groove's floor (the
    /// island's face deepest below the top, not its outer wall, which lies farther from the
    /// rim's middle on the axis), along the floor's normal toward the rim. Neither a step
    /// toward the rim's middle nor one in from the outer wall stays in the groove: both land in
    /// the pillar and read the groove as a boss. A groove 1 wide straddling the band's edge
    /// (16.5 to 17.5), and ones wholly inside the band, 0.5 and 0.3 wide (17.0 to 17.5, 17.2
    /// to 17.5).
    #[test]
    fn a_ring_groove_round_a_pillar_is_watched_in_its_void() {
        for (inner, outer) in [(16.5, 17.5), (17.0, 17.5), (17.2, 17.5)] {
            let b = grooved(inner, outer);
            let rim = crate::pick::edges(&b, &[[-20.0, 0.0, 10.0]], 1e-6)
                .unwrap()
                .unwrap()[0];
            let order = b.own_order();
            let e = order.edges[rim];
            let islands = crate::session::with_body("test", &b, |k, kb| {
                Ok(Some(islands_in_band(k, kb, &[(e, 3.0)])?))
            })
            .unwrap()
            .unwrap();
            assert_eq!(islands.len(), 1, "{inner} to {outer}");
            let p = islands[0].probe;
            // within the groove's radii, squared (ops computes no geometry, even in a test)
            let r2 = p.x * p.x + p.y * p.y;
            assert!(
                r2 > inner * inner && r2 < outer * outer && p.z > 8.0 && p.z < 10.0,
                "{inner} to {outer}: {p:?}"
            );
            assert_eq!(
                b.classify_point([p.x, p.y, p.z]).unwrap(),
                PointClass::Outside,
                "{inner} to {outer}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
