
    use super::*;

    fn region(points: &[[f64; 2]]) -> Region2 {
        let segs = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&[ax, ay], &[bx, by])| Seg2::Line {
                a: Vec2::new(ax, ay),
                b: Vec2::new(bx, by),
            })
            .collect();
        Region2 {
            outer: Loop2 { segs },
            holes: Vec::new(),
        }
    }

    #[test]
    fn corner_tail_ignores_unrelated_high_material_but_refuses_a_modified_continuation() {
        let from = Vec2::new(0.0, 0.0);
        let end = Vec2::new(0.0, 2.0);
        let run = |region: &Region2| {
            retarget_corner_tail(
                region,
                [from, end],
                from,
                Vec2::new(1.0, 0.0),
                10.0,
                0.5,
                1.0,
            )
        };
        for (points, refused) in [
            (
                [[0.0, 0.0], [0.0, 2.0], [3.0, 2.0], [3.0, 4.0], [6.0, 0.0]],
                false,
            ),
            (
                [[0.0, 0.0], [0.0, 2.0], [0.5, 2.25], [0.5, 4.0], [6.0, 0.0]],
                true,
            ),
        ] {
            let mut panel = region(&points);
            assert_eq!(
                run(&panel).err(),
                refused.then_some(CornerTailRefusal::ModifiedSide)
            );
            panel.outer = panel.outer.reversed();
            assert_eq!(
                run(&panel).err(),
                refused.then_some(CornerTailRefusal::ModifiedSide)
            );
        }
    }
    #[test]
    fn a_corner_setback_reports_retained_trimmed_and_new_boundary_runs() {
        let input = region(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
        let out = set_back_past_with_history(
            &input,
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            10.0,
            4.0,
            Vec2::new(1.0, 0.0),
            1.0,
        )
        .unwrap();
        let child = |segment| {
            Some([
                Some(CornerTailParent {
                    segment,
                    whole: false,
                }),
                None,
                None,
            ])
        };
        assert_eq!(
            out.outer,
            vec![
                Some(identity(0)),
                Some(identity(1)),
                child(2),
                child(3),
                None,
                child(3)
            ]
        );
        assert_eq!(out.region.outer.segs.len(), 6);
        assert_eq!(out.region.holes, input.holes);
    }

    #[test]
    fn restoring_a_corner_step_records_every_consumed_original_boundary() {
        let input = region(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
        let stepped = set_back_past(
            &input,
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            10.0,
            4.0,
            Vec2::new(1.0, 0.0),
            1.0,
        )
        .unwrap();
        let out = retarget_corner_tail_with_history(
            &stepped,
            [Vec2::new(0.0, 0.0), Vec2::new(0.0, 4.0)],
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            10.0,
            1.0,
            0.0,
        )
        .unwrap();
        assert_eq!(
            out.outer[0],
            Some([
                Some(CornerTailParent {
                    segment: 3,
                    whole: false
                }),
                Some(CornerTailParent {
                    segment: 4,
                    whole: false
                }),
                Some(CornerTailParent {
                    segment: 5,
                    whole: true
                }),
            ])
        );
        assert_eq!(out.outer[1], Some(identity(0)));
        assert_eq!(out.outer[2], Some(identity(1)));
        assert_eq!(
            out.outer[3],
            Some([
                Some(CornerTailParent {
                    segment: 2,
                    whole: false
                }),
                None,
                None
            ])
        );
        assert_eq!(out.region.outer.segs.len(), 4);
    }
    #[test]
    fn a_three_point_setback_reverses_the_new_bridge_parent_slot_with_its_contour() {
        let input = region(&[[0.0, 0.0], [0.0, 10.0], [10.0, 0.0]]);
        let child = |segment| {
            Some([
                Some(CornerTailParent {
                    segment,
                    whole: false,
                }),
                None,
                None,
            ])
        };
        let edit = |input: &Region2| {
            set_back_past_with_history(
                input,
                Vec2::new(0.0, 0.0),
                Vec2::new(0.0, 1.0),
                10.0,
                4.0,
                Vec2::new(1.0, 0.0),
                8.0,
            )
            .unwrap()
        };
        let forward = edit(&input);
        assert_eq!(
            forward.outer,
            vec![child(0), None, child(1), Some(identity(2))]
        );
        let mut reversed = input;
        reversed.outer = reversed.outer.reversed();
        let reverse = edit(&reversed);
        assert_eq!(
            reverse.outer,
            vec![Some(identity(0)), child(1), None, child(2)]
        );
    }

    #[test]
    fn restored_parent_extent_flags_follow_both_contour_directions() {
        let input = region(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
        let stepped = set_back_past(
            &input,
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            10.0,
            4.0,
            Vec2::new(1.0, 0.0),
            1.0,
        )
        .unwrap();
        for (reverse, indices, whole) in [
            (false, [3, 4, 5], [false, false, true]),
            (true, [0, 1, 2], [true, false, false]),
        ] {
            let source = if reverse {
                Region2 {
                    outer: stepped.outer.reversed(),
                    holes: stepped.holes.clone(),
                }
            } else {
                stepped.clone()
            };
            let out = retarget_corner_tail_with_history(
                &source,
                [Vec2::new(0.0, 0.0), Vec2::new(0.0, 4.0)],
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                10.0,
                1.0,
                0.0,
            )
            .unwrap();
            let ordinary = retarget_corner_tail(
                &source,
                [Vec2::new(0.0, 0.0), Vec2::new(0.0, 4.0)],
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                10.0,
                1.0,
                0.0,
            )
            .unwrap();
            assert_eq!(out.region, ordinary);
            let parents = out
                .outer
                .iter()
                .flatten()
                .find(|parents| parents.iter().flatten().count() == 3)
                .unwrap();
            assert_eq!(
                *parents,
                std::array::from_fn(|i| Some(CornerTailParent {
                    segment: indices[i],
                    whole: whole[i],
                }))
            );
            let retained = if reverse { 0 } else { 5 };
            let original_side = source.outer.segs[retained];
            assert!(
                original_side
                    == Seg2::Line {
                        a: Vec2::new(0.0, 4.0),
                        b: Vec2::new(0.0, 0.0)
                    }
                    || original_side
                        == Seg2::Line {
                            a: Vec2::new(0.0, 0.0),
                            b: Vec2::new(0.0, 4.0)
                        }
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
