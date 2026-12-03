
    use super::*;
    use crate::make_box;
    use solidcore::tab_slot::{check_slot, slot_outline, SlotSkip};
    use solidcore::Vec3;

    const TOL: f64 = 1.0e-3;

    /// F's Bottom (0,0,0)-(160,100,6) and P its top (z = 6, n = +z).
    fn bottom() -> (Body, Plane) {
        let b = make_box([0.0, 0.0, 0.0], [160.0, 100.0, 6.0]).unwrap();
        (
            b,
            Plane {
                normal: Vec3::Z,
                offset: 6.0,
            },
        )
    }

    /// 16.2 touch: Wall (20,30,6)-(140,36,66) standing on P is a joint, touching at 0, 6 thick;
    /// lifted to z = 10 it is `no_contact`, 4 apart. Neither body changes; tol 0 is refused.
    #[test]
    fn a_wall_on_p_is_a_touch_joint() {
        let (s, p) = bottom();
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let joint = wall.plate_pair(&s, p, TOL).unwrap().expect("joint");
        assert_eq!(joint.contact, Contact::Touch { delta: 0.0 });
        assert!((joint.faces.thickness - 6.0).abs() < 1e-9, "{joint:?}");
        let lifted = make_box([20.0, 30.0, 10.0], [120.0, 6.0, 60.0]).unwrap();
        match lifted.plate_pair(&s, p, TOL).unwrap() {
            Err(PairSkip::Contact(Contact::NoContact { distance })) => {
                assert!((distance - 4.0).abs() < 1e-2, "{distance}");
            }
            other => panic!("{other:?}"),
        }
        assert!(wall.plate_pair(&s, p, 0.0).is_err());
    }

    /// The slot face through ops: one hole-free region; a slot on it is cut, one past x = 160 is
    /// `at_edge`.
    #[test]
    fn the_slot_face_through_ops() {
        let (s, p) = bottom();
        let face = s.slot_face(p, TOL).unwrap();
        assert_eq!(face.len(), 1, "{face:?}");
        assert!(face[0].holes.is_empty());
        let inside = slot_outline(70.0, 10.0, (30.0, 36.0), 0.1).unwrap();
        assert_eq!(check_slot(&inside, &face[0], 0.5, TOL).unwrap(), None);
        let past = slot_outline(155.0, 10.0, (30.0, 36.0), 0.1).unwrap();
        assert_eq!(
            check_slot(&past, &face[0], 0.5, TOL).unwrap(),
            Some(SlotSkip::AtEdge)
        );
        assert!(s.slot_face(p, 0.0).is_err());
    }

    /// The strip through ops: Wall on P gives Σ, u [20, 140], w [30, 36]; with the run from the
    /// joint's face a (`strip_direction`) its band is [20, 140], no defects. Lifted: none.
    #[test]
    fn the_strip_through_ops() {
        let (s, p) = bottom();
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let joint = wall.plate_pair(&s, p, TOL).unwrap().expect("joint");
        let sigma = wall.strip(&s, p, TOL).unwrap().expect("a strip");
        let d = pc::strip_direction(p, joint.faces.a).unwrap();
        let (band, defects) = pc::strip_defects(&sigma, d, TOL).unwrap();
        let (lo, hi) = if d.x > 0.0 { band } else { (-band.1, -band.0) };
        assert!(
            (lo - 20.0).abs() < 1e-6 && (hi - 140.0).abs() < 1e-6,
            "{band:?} {d:?}"
        );
        assert!(defects.is_empty(), "{defects:?}");
        let lifted = make_box([20.0, 30.0, 10.0], [120.0, 6.0, 60.0]).unwrap();
        assert!(lifted.strip(&s, p, TOL).unwrap().is_none());
        assert!(wall.strip(&s, p, 0.0).is_err());
    }

    /// 16.2 the recipe through ops: Wall (20..140) on Bottom, count 2, W 10, e 5, c 0.1: one
    /// stretch [20, 140], tabs at 25 and 125 (along d; mirrored when d runs -x), both slots cut;
    /// a wall flush with S's edge at y = 100 gets its slots `at_edge`; lifted: `no_contact`.
    #[test]
    fn the_tab_slot_recipe_through_ops() {
        let (s, p) = bottom();
        let spec = TabSlotSpec {
            layout: Layout::Count(2),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.1,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 0,
            width_jitter: 0.0,
            tip_chamfer: 0.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let (d, plan) = wall
            .tab_slot_plan(&s, p, spec, TOL)
            .unwrap()
            .expect("joint");
        assert_eq!(plan.len(), 1, "{plan:?}");
        let tabs = plan[0].tabs.as_ref().expect("tabs");
        assert_eq!(tabs.len(), 2, "{tabs:?}");
        let x = |u: f64| u * d.x;
        let mut xs: Vec<f64> = tabs.iter().map(|t| x(t.start)).collect();
        xs.sort_by(f64::total_cmp);
        let want = if d.x > 0.0 {
            [25.0, 125.0]
        } else {
            [-135.0, -35.0]
        };
        assert!(
            (xs[0] - want[0]).abs() < 1e-6 && (xs[1] - want[1]).abs() < 1e-6,
            "{xs:?} {d:?}"
        );
        assert!(tabs.iter().all(|t| t.skip.is_none()), "{tabs:?}");
        // Tabs: h = t_S + protrusion = 7, from z -7 to the touch level 0, W wide along u.
        assert_eq!(s.slot_thickness(p, TOL).unwrap(), Some(6.0));
        for t in tabs {
            let tab = t.tab.as_ref().expect("a tab");
            let want = ts::tab_outline(t.start, 10.0, 7.0, 0.0).unwrap().unwrap();
            assert_eq!(tab, &want, "{t:?}");
        }
        // Prisms: the tab 10 x 6 x 7 under the wall (z -1..6 world, y 30..36), the slot
        // 10.2 x 6.2 through S with 0.5 past each face (z -0.5..6.5).
        let t = &tabs[0];
        let tab = tab_prism(p, d, t.tab.as_ref().expect("a tab"), t.faces).unwrap();
        let m = tab.mass_properties(1e-9).unwrap();
        assert!((m.volume - 420.0).abs() < 1e-6, "{m:?}");
        let cx = x(t.start) + 5.0 * d.x;
        let want = [cx, 33.0, 2.5];
        for (got, want) in m.centroid.iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "{m:?} {want:?}");
        }
        let slot = slot_prism(p, &t.slot, 6.0, 0.5).unwrap();
        let m = slot.mass_properties(1e-9).unwrap();
        assert!((m.volume - 10.2 * 6.2 * 7.0).abs() < 1e-6, "{m:?}");
        let want = [cx, 33.0, 3.0];
        for (got, want) in m.centroid.iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "{m:?} {want:?}");
        }
        assert!(slot_prism(p, &t.slot, 0.0, 0.5).is_err());
        let short = TabSlotSpec {
            protrusion: -7.0,
            ..spec
        };
        let (_, plan) = wall
            .tab_slot_plan(&s, p, short, TOL)
            .unwrap()
            .expect("joint");
        let tabs = plan[0].tabs.as_ref().expect("tabs");
        assert!(
            tabs.iter()
                .all(|t| matches!(t.tab, Err(TabSkip::TooShort { .. }))),
            "{tabs:?}"
        );
        let past = make_box([20.0, 94.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let (_, plan) = past
            .tab_slot_plan(&s, p, spec, TOL)
            .unwrap()
            .expect("joint");
        let skips: Vec<_> = plan
            .iter()
            .flat_map(|st| st.tabs.as_ref().expect("tabs").iter().map(|t| t.skip))
            .collect();
        assert!(
            !skips.is_empty() && skips.iter().all(|k| *k == Some(SlotSkip::AtEdge)),
            "{plan:?}"
        );
        let lifted = make_box([20.0, 30.0, 10.0], [120.0, 6.0, 60.0]).unwrap();
        assert!(matches!(
            lifted.tab_slot_plan(&s, p, spec, TOL).unwrap(),
            Err(PairSkip::Contact(Contact::NoContact { .. }))
        ));
    }

    /// Request 3: a seeded width variation. The same seed plans the same widths, another seed
    /// others; every slot is its tab plus the clearance each side, so both plates carry one
    /// layout; every tab stays inside the end distances of the contact.
    #[test]
    fn a_seeded_width_variation_is_deterministic_and_symmetric() {
        let (s, p) = bottom();
        let spec = TabSlotSpec {
            layout: Layout::Count(3),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.1,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 42,
            width_jitter: 3.0,
            tip_chamfer: 0.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let widths = |spec: TabSlotSpec| -> Vec<f64> {
            let (_, plan) = wall.tab_slot_plan(&s, p, spec, TOL).unwrap().unwrap();
            plan.iter()
                .flat_map(|st| st.tabs.as_ref().unwrap().iter().map(|t| t.width))
                .collect()
        };
        let a = widths(spec);
        assert_eq!(a, widths(spec));
        assert_ne!(a, widths(TabSlotSpec { seed: 43, ..spec }));
        assert!(a.iter().any(|w| (w - 10.0).abs() > 1e-9), "{a:?}");
        let (_, plan) = wall.tab_slot_plan(&s, p, spec, TOL).unwrap().unwrap();
        assert!(plan
            .iter()
            .flat_map(|st| st.tabs.as_ref().unwrap())
            .all(|t| t.skip.is_none()));
        let cut = wall.tab_slot_cut(&s, p, spec, TOL).unwrap().expect("joint");
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        let sum: f64 = a.iter().sum();
        assert!((v(&cut.tab_plate) - (43200.0 + sum * 6.0 * 7.0)).abs() < 1e-6);
        let slots: f64 = a.iter().map(|w| (w + 0.2) * 6.2 * 6.0).sum();
        assert!((v(&cut.slot_plate) - (96000.0 - slots)).abs() < 1e-6);
    }

    /// Request 3, on a resize: Wall grown from 120 to 130 long (x 20..140 to 20..150), the same
    /// seed, jitter and three tabs, with room enough that no width is clamped. The tabs move
    /// with the ends, but each keeps its width's offset from the nominal 10.
    #[test]
    fn a_resized_plate_keeps_each_tabs_width_offset() {
        let (s, p) = bottom();
        let spec = TabSlotSpec {
            layout: Layout::Count(3),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.1,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 42,
            width_jitter: 3.0,
            tip_chamfer: 0.0,
        };
        let tabs = |length: f64| -> Vec<(f64, f64)> {
            let wall = make_box([20.0, 30.0, 6.0], [length, 6.0, 60.0]).unwrap();
            let (_, plan) = wall.tab_slot_plan(&s, p, spec, TOL).unwrap().unwrap();
            plan.iter()
                .flat_map(|st| st.tabs.as_ref().unwrap().iter())
                .map(|t| (t.start, t.width - spec.width))
                .collect()
        };
        let short = tabs(120.0);
        let long = tabs(130.0);
        assert_eq!((short.len(), long.len()), (3, 3), "{short:?} {long:?}");
        assert!(short.iter().any(|t| t.1.abs() > 1e-9), "{short:?}");
        assert!((short[2].0 - long[2].0).abs() > 1.0, "{short:?} {long:?}");
        for (a, b) in short.iter().zip(&long) {
            assert!((a.1 - b.1).abs() < 1e-9, "{short:?} {long:?}");
        }
    }

    /// Request 4: a tip chamfer takes a 2 x 2 triangle off each of a tab's two free corners
    /// (4 mm2, 6 mm deep: 24 mm3 a tab); the slot keeps its full rectangle; too big is refused.
    #[test]
    fn a_tip_chamfer_trims_the_tab_and_not_the_slot() {
        let (s, p) = bottom();
        let spec = TabSlotSpec {
            layout: Layout::Count(2),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.1,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 1,
            width_jitter: 0.0,
            tip_chamfer: 2.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let plain = wall
            .tab_slot_cut(
                &s,
                p,
                TabSlotSpec {
                    tip_chamfer: 0.0,
                    ..spec
                },
                TOL,
            )
            .unwrap()
            .expect("joint");
        let cham = wall.tab_slot_cut(&s, p, spec, TOL).unwrap().expect("joint");
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        assert!((v(&plain.tab_plate) - v(&cham.tab_plate) - 2.0 * 24.0).abs() < 1e-6);
        assert!((v(&plain.slot_plate) - v(&cham.slot_plate)).abs() < 1e-9);
        // Half the width (5) or more is refused.
        let big = TabSlotSpec {
            tip_chamfer: 5.0,
            ..spec
        };
        assert!(wall.tab_slot_plan(&s, p, big, TOL).is_err());
    }

    /// 16.2 the recipe applied: Wall on Bottom, count 2: T gains two 10 x 6 x 7 tabs (43200 +
    /// 840), S loses two 10.2 x 6.2 slots through its 6 (96000 - 758.88); the inputs are
    /// untouched. Lifted: `no_contact`, nothing made.
    #[test]
    fn the_tab_slot_recipe_applied() {
        let (s, p) = bottom();
        let spec = TabSlotSpec {
            layout: Layout::Count(2),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.1,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 0,
            width_jitter: 0.0,
            tip_chamfer: 0.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let cut = wall.tab_slot_cut(&s, p, spec, TOL).unwrap().expect("joint");
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        assert!(
            (v(&cut.tab_plate) - 44040.0).abs() < 1e-6,
            "{}",
            v(&cut.tab_plate)
        );
        let want = 96000.0 - 2.0 * 10.2 * 6.2 * 6.0;
        assert!(
            (v(&cut.slot_plate) - want).abs() < 1e-6,
            "{}",
            v(&cut.slot_plate)
        );
        assert!((v(&wall) - 43200.0).abs() < 1e-6);
        assert!((v(&s) - 96000.0).abs() < 1e-6);
        assert_eq!(
            cut.plan,
            wall.tab_slot_plan(&s, p, spec, TOL).unwrap().unwrap().1
        );
        let lifted = make_box([20.0, 30.0, 10.0], [120.0, 6.0, 60.0]).unwrap();
        assert!(matches!(
            lifted.tab_slot_cut(&s, p, spec, TOL).unwrap(),
            Err(PairSkip::Contact(Contact::NoContact { .. }))
        ));
    }

    /// The two clearances differ: clearance 0.1 along the edge, 0.4 across the thickness. Wall on
    /// Bottom, count 2, 10 wide tabs in the 6 thick Wall: each slot is 10.2 x 6.8 through S's 6.
    #[test]
    fn the_tab_slot_takes_the_clearance_along_and_the_thickness_clearance_across() {
        let (s, p) = bottom();
        let spec = TabSlotSpec {
            layout: Layout::Count(2),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.4,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 0,
            width_jitter: 0.0,
            tip_chamfer: 0.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let cut = wall.tab_slot_cut(&s, p, spec, TOL).unwrap().expect("joint");
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        assert!(
            (v(&cut.tab_plate) - 44040.0).abs() < 1e-6,
            "{}",
            v(&cut.tab_plate)
        );
        let want = 96000.0 - 2.0 * (10.0 + 2.0 * 0.1) * (6.0 + 2.0 * 0.4) * 6.0;
        assert!(
            (v(&cut.slot_plate) - want).abs() < 1e-6,
            "{}",
            v(&cut.slot_plate)
        );
    }

    fn spec2() -> TabSlotSpec {
        TabSlotSpec {
            layout: Layout::Count(2),
            width: 10.0,
            end_distance: 5.0,
            clearance: 0.1,
            thickness_clearance: 0.1,
            min_land: 0.5,
            protrusion: 1.0,
            overshoot: 0.5,
            seed: 0,
            width_jitter: 0.0,
            tip_chamfer: 0.0,
        }
    }

    /// 16.2 overlap found and trimmed [M2]: Wall sunk 4 into Bottom (z 2..66) is an overlap joint,
    /// and its plan (strip, plate faces, tabs, slots) is the plan of the same wall already trimmed
    /// to P (z 6..66). Applied, S loses the same two slots.
    #[test]
    fn an_overlap_is_planned_as_the_trimmed_plate() {
        let (s, p) = bottom();
        let sunk = make_box([20.0, 30.0, 2.0], [120.0, 6.0, 64.0]).unwrap();
        let trimmed = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let joint = sunk.plate_pair(&s, p, TOL).unwrap().expect("joint");
        assert_eq!(joint.contact, Contact::Overlap);
        let want = trimmed.plate_pair(&s, p, TOL).unwrap().expect("joint");
        assert_eq!(joint.faces, want.faces);
        assert!(sunk.strip(&s, p, TOL).unwrap().is_some());
        // The section carries float noise (1e-13) the trimmed plate's face does not: the same
        // plan within 1e-9.
        let (d, plan) = sunk
            .tab_slot_plan(&s, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        let (want_d, want) = trimmed
            .tab_slot_plan(&s, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        assert_eq!(d, want_d);
        assert_eq!(plan.len(), want.len(), "{plan:?}");
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        for (got, want) in plan.iter().zip(&want) {
            assert!(near(got.stretch.0, want.stretch.0) && near(got.stretch.1, want.stretch.1));
            let (got, want) = (got.tabs.as_ref().unwrap(), want.tabs.as_ref().unwrap());
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(want) {
                assert!(near(g.start, w.start), "{g:?} {w:?}");
                assert_eq!(g.skip, w.skip);
                assert!(g.tab.is_ok() && w.tab.is_ok());
                assert!(near(g.faces.0, w.faces.0) && near(g.faces.1, w.faces.1));
            }
        }
        let cut = sunk
            .tab_slot_cut(&s, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        let v = cut.slot_plate.mass_properties(1e-9).unwrap().volume;
        assert!((v - (96000.0 - 2.0 * 10.2 * 6.2 * 6.0)).abs() < 1e-6, "{v}");
    }

    /// The overlap applied [M2]: Wall sunk 4 into Bottom gets the tabs of the wall trimmed to P,
    /// and T and S share no material: their intersection is empty, and T is the trimmed wall's
    /// 43200 plus two 10 x 6 x 7 tabs.
    #[test]
    fn an_overlap_cut_shares_no_material_with_the_slot_plate() {
        let (s, p) = bottom();
        let sunk = make_box([20.0, 30.0, 2.0], [120.0, 6.0, 64.0]).unwrap();
        let cut = sunk
            .tab_slot_cut(&s, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        assert!(
            (v(&cut.tab_plate) - 44040.0).abs() < 1e-6,
            "{}",
            v(&cut.tab_plate)
        );
        let common = boolean(
            cut.tab_plate.copy().unwrap(),
            cut.slot_plate.copy().unwrap(),
            BooleanOp::Intersect,
        )
        .unwrap();
        let shared = common.map_or(0.0, |b| v(&b));
        assert!(shared.abs() < 1e-6, "{shared}");
        assert!((v(&sunk) - 120.0 * 6.0 * 64.0).abs() < 1e-6);
    }

    /// 16.2 none: a wall beside S (x 200..320) meets P nowhere: `no_contact`, 40 apart; the recipe
    /// makes nothing.
    #[test]
    fn a_wall_beside_s_is_no_joint() {
        let (s, p) = bottom();
        let beside = make_box([200.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        match beside.plate_pair(&s, p, TOL).unwrap() {
            Err(PairSkip::Contact(Contact::NoContact { distance })) => {
                assert!((distance - 40.0).abs() < 1e-2, "{distance}");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            beside.tab_slot_cut(&s, p, spec2(), TOL).unwrap(),
            Err(PairSkip::Contact(Contact::NoContact { .. }))
        ));
    }

    /// 16.2 swapped [m10]: Bottom as the tab plate on the wall's foot (z = 6, n = -z) lies face to
    /// face; the wall as tab plate on Bottom's top is a joint, so the pair is `swapped`.
    #[test]
    fn a_plate_under_a_wall_is_swapped() {
        let (bottom, q) = bottom();
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let foot = Plane {
            normal: -Vec3::Z,
            offset: -6.0,
        };
        assert!(matches!(
            bottom.plate_pair(&wall, foot, TOL).unwrap(),
            Err(PairSkip::NotSquare(None))
        ));
        assert_eq!(
            bottom.plate_pair_swapped(&wall, foot, q, TOL).unwrap(),
            Err(PairSkip::Swapped)
        );
        assert!(wall
            .plate_pair_swapped(&bottom, q, foot, TOL)
            .unwrap()
            .is_ok());
    }

    /// 16.2 passes through [m22]: Wall sunk through Bottom (z -2..66) overlaps S and runs out of
    /// its far face (z = 0): `passes_through`, and the recipe makes nothing; flush with the far
    /// face (z 0..66) it is an overlap joint, as is the wall sunk 4.
    #[test]
    fn a_wall_through_s_passes_through() {
        let (s, p) = bottom();
        let through = make_box([20.0, 30.0, -2.0], [120.0, 6.0, 68.0]).unwrap();
        assert_eq!(
            through.plate_pair(&s, p, TOL).unwrap(),
            Err(PairSkip::PassesThrough)
        );
        assert!(matches!(
            through.tab_slot_cut(&s, p, spec2(), TOL).unwrap(),
            Err(PairSkip::PassesThrough)
        ));
        let flush = make_box([20.0, 30.0, 0.0], [120.0, 6.0, 66.0]).unwrap();
        let joint = flush.plate_pair(&s, p, TOL).unwrap().expect("joint");
        assert_eq!(joint.contact, Contact::Overlap);
    }

    /// 16.2 two joints on one S, apart: walls at y 30..36 and 60..66 on Bottom are each a joint;
    /// cut one after the other (the second on the first's S), S loses four slots and each wall
    /// gains two tabs.
    #[test]
    fn two_walls_apart_on_one_s() {
        let (s, p) = bottom();
        let a = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let b = make_box([20.0, 60.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let first = a.tab_slot_cut(&s, p, spec2(), TOL).unwrap().expect("joint");
        let second = b
            .tab_slot_cut(&first.slot_plate, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        let slot = 10.2 * 6.2 * 6.0;
        assert!((v(&second.slot_plate) - (96000.0 - 4.0 * slot)).abs() < 1e-6);
        assert!((v(&first.tab_plate) - 44040.0).abs() < 1e-6);
        assert!((v(&second.tab_plate) - 44040.0).abs() < 1e-6);
        let tabs = |c: &TabSlotCut| {
            c.plan
                .iter()
                .flat_map(|st| st.tabs.as_ref().unwrap())
                .filter(|t| t.skip.is_none())
                .count()
        };
        assert_eq!((tabs(&first), tabs(&second)), (2, 2));
    }

    /// 16.2 several contacts and the face pick: an L of T standing on P and lying against S's
    /// end face x = 160 meets S in two planes; with no `near` that is `several_contacts`; a
    /// `near` on either contact chooses it; one equally near both (10 mm from each) is `several_contacts`.
    #[test]
    fn several_contacts_and_the_face_pick() {
        let (s, p) = bottom();
        let side = Plane {
            normal: Vec3::X,
            offset: 160.0,
        };
        let t = union_all(vec![
            make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap(),
            make_box([140.0, 30.0, 26.0], [20.0, 6.0, 40.0]).unwrap(),
            make_box([160.0, 30.0, -20.0], [60.0, 6.0, 86.0]).unwrap(),
        ])
        .unwrap();
        let planes = [p, side];
        assert_eq!(
            t.plate_pair_near(&s, &planes, None, TOL).unwrap(),
            Err(PairSkip::SeveralContacts)
        );
        let pick = |q: [f64; 3]| {
            t.plate_pair_near(&s, &planes, Some(Point3::new(q[0], q[1], q[2])), TOL)
                .unwrap()
        };
        assert_eq!(pick([80.0, 33.0, 6.0]).unwrap().0, p);
        assert_eq!(pick([160.0, 33.0, 3.0]).unwrap().0, side);
        assert_eq!(pick([150.0, 33.0, 6.0]), Err(PairSkip::SeveralContacts));
        assert_eq!(t.plate_pair_near(&s, &[], None, TOL), Err(Error::Argument));
    }

    /// 16.2 two joints on one S meeting (design 5.7 `meets_other_joint`): walls apart (y 30..36
    /// and 60..66) are both made; a wall crossing the first (x 27..33, y 20..100) has a slot
    /// meeting the first wall's, so it is skipped naming joint 0. A pair with no joint keeps its
    /// own skip; a bad plate index is refused.
    #[test]
    fn two_walls_meeting_on_one_s() {
        let (s, p) = bottom();
        let a = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let b = make_box([20.0, 60.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let cross = make_box([27.0, 20.0, 6.0], [6.0, 80.0, 60.0]).unwrap();
        let beside = make_box([200.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let plates = [s, a, b, cross, beside];
        let run = |joints: &[(usize, usize, Plane)]| {
            tab_slot_joints(&plates, joints, spec2(), TOL).unwrap()
        };
        assert_eq!(run(&[(1, 0, p), (2, 0, p)]), vec![None, None]);
        assert_eq!(
            run(&[(1, 0, p), (3, 0, p), (2, 0, p)]),
            vec![None, Some(JointSkip::MeetsOtherJoint(0)), None]
        );
        assert_eq!(
            run(&[(3, 0, p), (1, 0, p)]),
            vec![None, Some(JointSkip::MeetsOtherJoint(0))]
        );
        assert!(matches!(
            run(&[(4, 0, p)]).as_slice(),
            [Some(JointSkip::Pair(PairSkip::Contact(
                Contact::NoContact { .. }
            )))]
        ));
        assert_eq!(
            tab_slot_joints(&plates, &[(9, 0, p)], spec2(), TOL),
            Err(Error::Argument)
        );
    }

    /// 16.2 another direction (design 5.7 `other_direction`): Bottom takes the wall's joint along
    /// Z; a post on Bottom's end face x = 160 asks it for X, so it is skipped naming joint 0. The
    /// wall again on P (Z, the same axis) is not skipped for direction.
    #[test]
    fn a_plate_takes_one_direction() {
        let (s, p) = bottom();
        let side = Plane {
            normal: Vec3::X,
            offset: 160.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let post = make_box([160.0, 20.0, 1.0], [40.0, 60.0, 4.0]).unwrap();
        let other = make_box([20.0, 60.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        assert!(post.plate_pair(&s, side, TOL).unwrap().is_ok());
        let plates = [s, wall, post, other];
        let run = |joints: &[(usize, usize, Plane)]| {
            tab_slot_joints(&plates, joints, spec2(), TOL).unwrap()
        };
        assert_eq!(
            run(&[(1, 0, p), (2, 0, side), (3, 0, p)]),
            vec![None, Some(JointSkip::OtherDirection(0)), None]
        );
        assert_eq!(
            run(&[(2, 0, side), (1, 0, p)]),
            vec![None, Some(JointSkip::OtherDirection(0))]
        );
    }

    /// A joint that cuts nothing holds no direction: a wall flush with Bottom's edge y = 100 has
    /// every slot `at_edge`, so the post on x = 160 after it still gets its X joint; the wall
    /// that cuts does hold Z against the post.
    #[test]
    fn a_joint_that_cuts_nothing_takes_no_direction() {
        let (s, p) = bottom();
        let side = Plane {
            normal: Vec3::X,
            offset: 160.0,
        };
        let flush = make_box([20.0, 94.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let post = make_box([160.0, 20.0, 1.0], [40.0, 60.0, 4.0]).unwrap();
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let plates = [s, flush, post, wall];
        let run = |joints: &[(usize, usize, Plane)]| {
            tab_slot_joints(&plates, joints, spec2(), TOL).unwrap()
        };
        assert_eq!(run(&[(1, 0, p), (2, 0, side)]), vec![None, None]);
        assert_eq!(
            run(&[(3, 0, p), (2, 0, side)]),
            vec![None, Some(JointSkip::OtherDirection(0))]
        );
    }

    /// 16.2 walls on both faces of a shelf (design 5.7 `meets_other_joint`): a wall hanging
    /// under Bottom (P' z = 0, normal -Z) right under the wall on P cuts the same slots, so it
    /// is skipped naming joint 0; one hanging under y 60..66 is apart.
    #[test]
    fn walls_on_both_faces_of_a_shelf() {
        let (s, p) = bottom();
        let under = Plane {
            normal: -Vec3::Z,
            offset: 0.0,
        };
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let below = make_box([20.0, 30.0, -60.0], [120.0, 6.0, 60.0]).unwrap();
        let apart = make_box([20.0, 60.0, -60.0], [120.0, 6.0, 60.0]).unwrap();
        assert!(below.plate_pair(&s, under, TOL).unwrap().is_ok());
        let plates = [s, wall, below, apart];
        let run = |joints: &[(usize, usize, Plane)]| {
            tab_slot_joints(&plates, joints, spec2(), TOL).unwrap()
        };
        assert_eq!(
            run(&[(1, 0, p), (2, 0, under)]),
            vec![None, Some(JointSkip::MeetsOtherJoint(0))]
        );
        assert_eq!(
            run(&[(2, 0, under), (1, 0, p)]),
            vec![None, Some(JointSkip::MeetsOtherJoint(0))]
        );
        assert_eq!(run(&[(1, 0, p), (3, 0, under)]), vec![None, None]);
    }

    /// Design v2 11.3's ids for every [`JointSkip`]; a pair skip keeps the pair's id.
    #[test]
    fn joint_skips_name_their_reason_ids() {
        assert_eq!(JointSkip::Pair(PairSkip::Swapped).reason_id(), "swapped");
        assert_eq!(
            JointSkip::Pair(PairSkip::PassesThrough).reason_id(),
            "passes_through"
        );
        assert_eq!(
            JointSkip::MeetsOtherJoint(0).reason_id(),
            "meets_other_plate_joint"
        );
        assert_eq!(JointSkip::OtherDirection(1).reason_id(), "other_direction");
    }

    /// Design v2 6.4: two made laser tabs bring 6 + 6 faces to each plate; a skipped slot, a
    /// tab too short and a stretch with no tabs bring none.
    #[test]
    fn tool_faces_count_made_tabs() {
        use solidcore::tab_slot::{tab_outline, StretchSkip, TabSkip};
        let tab = |start: f64, skip: Option<SlotSkip>, short: bool| {
            let outline = tab_outline(start, 18.0, 12.0, 0.0).unwrap().unwrap();
            TabPlan {
                start,
                width: 18.0,
                slot: outline.clone(),
                skip,
                tab: if short {
                    Err(TabSkip::TooShort { length: -1.0 })
                } else {
                    Ok(outline)
                },
                faces: (0.0, 6.0),
            }
        };
        let plan = [
            StretchPlan {
                stretch: (0.0, 100.0),
                tabs: Ok(vec![
                    tab(10.0, None, false),
                    tab(40.0, Some(SlotSkip::AtEdge), false),
                    tab(60.0, None, true),
                    tab(80.0, None, false),
                ]),
            },
            StretchPlan {
                stretch: (110.0, 115.0),
                tabs: Err(StretchSkip::TooShort {
                    length: 5.0,
                    need: 24.0,
                    most: 0,
                }),
            },
        ];
        assert_eq!(tool_faces(&plan), (12, 12));
        assert_eq!(tool_faces(&[]), (0, 0));
    }

    /// Design v2 6.4 per plate: two walls apart on Bottom, 2 laser tabs each, bring 6 faces a tab
    /// to each wall and 6 a slot to Bottom (24); a skipped joint brings none. The caps: past
    /// `max` is `too_many_tool_faces`, past `slow` is `slow`, at either is not; the plate with the
    /// most faces (the first of equals) is named.
    #[test]
    fn tool_faces_sum_per_plate_and_cap() {
        let (s, p) = bottom();
        let a = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let b = make_box([20.0, 60.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let cross = make_box([27.0, 20.0, 6.0], [6.0, 80.0, 60.0]).unwrap();
        let plates = [s, a, b, cross];
        let (skips, faces) =
            tab_slot_tool_faces(&plates, &[(1, 0, p), (2, 0, p)], spec2(), TOL).unwrap();
        assert_eq!(skips, vec![None, None]);
        assert_eq!(faces, vec![24, 12, 12, 0]);
        let (skips, faces) =
            tab_slot_tool_faces(&plates, &[(1, 0, p), (3, 0, p)], spec2(), TOL).unwrap();
        assert_eq!(skips, vec![None, Some(JointSkip::MeetsOtherJoint(0))]);
        assert_eq!(faces, vec![12, 12, 0, 0]);
        assert_eq!(
            tab_slot_tool_faces(&plates, &[(9, 0, p)], spec2(), TOL),
            Err(Error::Argument)
        );
        assert_eq!(check_tool_faces(&[24, 12, 12], 2_000, 800), None);
        assert_eq!(check_tool_faces(&[], MAX_TOOL_FACES, SLOW_TOOL_FACES), None);
        assert_eq!(
            check_tool_faces(&[800, 2_000], 2_000, 800).map(|c| c.reason_id()),
            Some("slow")
        );
        assert_eq!(
            check_tool_faces(&[801, 900, 900], 2_000, 800),
            Some(ToolFaceCap::Slow {
                plate: 1,
                faces: 900
            })
        );
        let over = check_tool_faces(&[12, 2_150], MAX_TOOL_FACES, SLOW_TOOL_FACES).unwrap();
        assert_eq!(
            over,
            ToolFaceCap::TooMany {
                plate: 1,
                faces: 2_150
            }
        );
        assert_eq!(over.reason_id(), "too_many_tool_faces");
        assert_eq!(
            check_tool_faces(&[24], 20, 10).map(|c| c.reason_id()),
            Some("too_many_tool_faces")
        );
    }

    /// Design 5.6 per tab: S (0,0,0)-(160,100,12) with x > 80 stepped up to z 6, Wall on its
    /// top, count 2: the tab over the 12 is 13 long and its slot cuts 12, the one over the 6 is
    /// 7 long and cuts 6 (T 43200 + 780 + 420, S 144000 - 10.2 x 6.2 x 18). The step at x = 30,
    /// under the first slot: that tab is `uneven_far_side` and only the other is made.
    #[test]
    fn each_tab_reads_the_slot_thickness_under_it() {
        let stepped = |x: f64| {
            let whole = make_box([0.0, 0.0, 0.0], [160.0, 100.0, 12.0]).unwrap();
            let step = make_box([x, 0.0, 0.0], [160.0 - x, 100.0, 6.0]).unwrap();
            boolean(whole, step, BooleanOp::Subtract).unwrap().unwrap()
        };
        let p = Plane {
            normal: Vec3::Z,
            offset: 12.0,
        };
        let wall = make_box([20.0, 30.0, 12.0], [120.0, 6.0, 60.0]).unwrap();
        let v = |b: &Body| b.mass_properties(1e-9).unwrap().volume;
        let s = stepped(80.0);
        let cut = wall
            .tab_slot_cut(&s, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        let tabs: Vec<_> = cut
            .plan
            .iter()
            .filter_map(|st| st.tabs.as_ref().ok())
            .flatten()
            .collect();
        assert_eq!(tabs.len(), 2, "{tabs:?}");
        assert!(tabs.iter().all(|t| t.skip.is_none()), "{tabs:?}");
        let far = |t: &TabPlan| s.slot_thickness_under(p, &t.slot.outer, TOL).unwrap();
        assert_eq!(far(tabs[0]), FarSide::Thickness(12.0));
        assert_eq!(far(tabs[1]), FarSide::Thickness(6.0));
        let want = 43200.0 + 780.0 + 420.0;
        assert!(
            (v(&cut.tab_plate) - want).abs() < 1e-6,
            "{}",
            v(&cut.tab_plate)
        );
        let want = 144000.0 - 10.2 * 6.2 * 18.0;
        assert!(
            (v(&cut.slot_plate) - want).abs() < 1e-6,
            "{}",
            v(&cut.slot_plate)
        );
        let s = stepped(30.0);
        let cut = wall
            .tab_slot_cut(&s, p, spec2(), TOL)
            .unwrap()
            .expect("joint");
        let skips: Vec<_> = cut
            .plan
            .iter()
            .filter_map(|st| st.tabs.as_ref().ok())
            .flatten()
            .map(|t| t.skip)
            .collect();
        assert_eq!(skips, vec![Some(SlotSkip::UnevenFarSide), None]);
        assert_eq!(SlotSkip::UnevenFarSide.reason_id(), "uneven_far_side");
        assert_eq!(SlotSkip::NoFarSide.reason_id(), "no_far_side");
        assert!(
            (v(&cut.tab_plate) - 43620.0).abs() < 1e-6,
            "{}",
            v(&cut.tab_plate)
        );
        let want = 160.0 * 100.0 * 12.0 - 130.0 * 100.0 * 6.0 - 10.2 * 6.2 * 6.0;
        assert!(
            (v(&cut.slot_plate) - want).abs() < 1e-6,
            "{}",
            v(&cut.slot_plate)
        );
    }

    /// 16.2 quick reject by boxes (design v2 5.2, [m18]): a wall whose box is 40 from S's is
    /// skipped `no_contact` with its distance before any plate reading; a wall standing on S is
    /// still made.
    #[test]
    fn boxes_apart_are_no_contact_at_once() {
        let (s, p) = bottom();
        let wall = make_box([20.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        let beside = make_box([200.0, 30.0, 6.0], [120.0, 6.0, 60.0]).unwrap();
        assert_eq!(boxes_gap(&wall, &s, TOL).unwrap(), None);
        let gap = boxes_gap(&beside, &s, TOL).unwrap().unwrap();
        assert!((gap - 40.0).abs() < 1e-6, "{gap}");
        let plates = [s, wall, beside];
        match tab_slot_joints(&plates, &[(1, 0, p), (2, 0, p)], spec2(), TOL)
            .unwrap()
            .as_slice()
        {
            [None, Some(JointSkip::Pair(PairSkip::Contact(Contact::NoContact { distance })))] => {
                assert!((distance - 40.0).abs() < 1e-2, "{distance}");
            }
            other => panic!("{other:?}"),
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
