    use super::*;
    use fab_elec_core::{BBox, BlockId, FeatureRef, PolySet, SolverId, P};
    use std::sync::Arc;

    #[test]
    fn drawn_shapes_commit_once_and_undo_with_inner_contours_intact() {
        use fab_elec_core::{Canon, Contour};
        use fab_elec_parts::Forbid;
        let mut design = fab_elec_fixtures::ledctl();
        let unit = design.units[0].id;
        let board = Arc::make_mut(design.units[0].board.as_mut().unwrap());
        let inner = Contour::circle(P::mm(4.0, 6.0), 500_000);
        board.outline.push(inner.clone());
        let before = board.content_hash();
        let p = [P::new(0, 0), P::new(0, 60), P::new(30, 30), P::new(60, 60), P::new(60, 0)];
        let contour = Contour::new(p[1..].iter().copied().fold(fab_elec_core::Path::new(p[0]), fab_elec_core::Path::line));
        let layers = LayerSet::one(LayerId::B_CU);
        let plans = [outline(&design, unit, &p).unwrap(), keepout(&design, unit, &p, layers, Forbid::VIAS, "fixture").unwrap(),
            cutout(&design, unit, &p, "slot").unwrap()];
        for plan in plans {
            let [DesignOp::Board { op, .. }] = plan.ops.as_slice() else { panic!("one board op for {}", plan.label) };
            match op {
                BoardOp::SetOutline(rings) => assert_eq!(rings, &[contour.clone(), inner.clone()]),
                BoardOp::Add(Item::Keepout(k)) => {
                    assert_eq!(k.area, PolySet::from_ring_nonzero(p.to_vec()));
                    assert_eq!((k.layers, k.forbid, k.reason.as_str(), &k.origin), (layers, Forbid::VIAS, "fixture", &Origin::Authored));
                }
                BoardOp::Add(Item::Cutout(c)) => assert_eq!((&c.contour, c.name.as_str(), &c.origin), (&contour, "slot", &Origin::Authored)),
                _ => panic!("unexpected op for {}", plan.label),
            }
            let steps = design.apply_all(&plan.ops, false).unwrap();
            let [step] = steps.as_slice() else { panic!("one undo step for {}", plan.label) };
            design.apply_all(&step.inverse(), true).unwrap();
            assert_eq!(design.units[0].board.as_ref().unwrap().content_hash(), before);
        }
    }

    #[test]
    fn drawn_shapes_validate_the_input_ring_before_normalisation() {
        let design = fab_elec_fixtures::ledctl();
        let unit = design.units[0].id;
        let p = P::new;
        for (points, why) in [
            (vec![p(1, 2), p(3, 4), p(1, 2)], "three distinct"),
            (vec![p(0, 0), p(2, 1), p(4, 2)], "zero area"),
            (vec![p(0, 0), p(5, 5), p(0, 4), p(4, 0)], "crosses itself"),
            (vec![p(0, 0), p(4, 0), p(2, 0), p(2, 4)], "crosses itself"),
        ] {
            for result in [outline(&design, unit, &points), cutout(&design, unit, &points, "slot"),
                keepout(&design, unit, &points, LayerSet::one(LayerId::F_CU), fab_elec_parts::Forbid::ALL, "")] {
                assert!(result.unwrap_err().contains(why));
            }
        }
        let closed = [p(0, 0), p(2, 0), p(2, 0), p(4, 0), p(4, 4), p(0, 0)];
        assert!(outline(&design, unit, &closed).is_ok(), "redundant vertices still describe a triangle");
    }

    #[test]
    fn stitch_rows_clear_holes_and_accept_tangent_disks_across_tile_seams() {
        // Two kept tile pieces meet at x = 0. Their notches join to make a rectangular hole.
        let rect = |x0, y0, x1, y1| PolySet::rect(BBox::new(P::new(x0, y0), P::new(x1, y1)));
        let hole = rect(-3, -2, 3, 2);
        let left = rect(-20, -15, 0, 15).difference(&hole);
        let right = rect(0, -15, 20, 15).difference(&hole);
        let mut sites = std::collections::BTreeSet::new();
        stitch_rows(&PolySet::union_all([&left, &right]), 1, 5, &mut sites);

        // The outer rectangle shrinks by the pad radius. At the hole, the exclusion has
        // round corners: a 3-4-5 tangent is legal, as is a disk centred across the tile seam.
        for x in -20_i32..=20 {
            for y in -15_i32..=15 {
                let dx = (x.abs() - 3).max(0);
                let dy = (y.abs() - 2).max(0);
                let fits = x.abs() <= 15 && y.abs() <= 10 && dx * dx + dy * dy >= 25;
                assert_eq!(sites.contains(&P::new(x, y)), fits, "disk centred at ({x}, {y})");
            }
        }
    }

    #[test]
    fn stitch_uses_kept_copper_and_current_rules_in_one_undo() {
        use std::collections::BTreeSet;
        use fab_elec_board::{BoardNet, Islands, Track};
        use fab_elec_core::{clearance, mm, Canon, ClassId, Contour, Path, Shape};
        use fab_elec_design::{engines, UnitKind};
        let unit = BoardId(0);
        let (ground, signal) = (NetId(0), NetId(1));
        let mut board = Board::new(unit, "stitch");
        board.nets = ["GND", "SIG"].map(|name| BoardNet { name: name.into(), class: ClassId(0) }).into();
        board.outline.push(Contour::rect(P::mm(-11.0, -11.0), P::mm(11.0, 11.0), 0));
        for layer in [LayerId::F_CU, LayerId::B_CU] {
            let id = board.alloc_id();
            board.zones.push(Zone { id, name: "ground".into(), net: Some(ground), layers: LayerSet::one(layer),
                area: Area::Board, priority: 0, settings: ZoneSettings { islands: Islands::Keep, ..Default::default() },
                locked: false, origin: Origin::Authored });
        }
        let segment = Shape::Segment { a: P::mm(-10.0, 0.0), b: P::mm(10.0, 0.0), w: mm(0.3) };
        let id = board.alloc_id();
        board.tracks.push(Track { id, net: signal, layer: LayerId::F_CU, w: mm(0.3), widths: None,
            path: Path::new(P::mm(-10.0, 0.0)).line(P::mm(10.0, 0.0)), ends: [Anchor::Free; 2],
            locked: false, origin: Origin::Authored });
        let id = board.alloc_id();
        board.vias.push(Via { id, net: ground, pad: mm(0.45), drill: mm(0.3), at: P::mm(4.0, 5.0),
            span: (LayerId::F_CU, LayerId::B_CU), kind: ViaKind::Through, tent: Tent::Both,
            backdrill: None, flash: Flash::All, locked: false, origin: Origin::Authored });
        board.reindex();
        let before = board.content_hash();
        let mut design = Design { units: vec![Unit { id: unit, name: "stitch".into(), kind: UnitKind::Board,
            circuit: Arc::default(), board: Some(Arc::new(board)), supplied: vec![], factory: None }], ..Default::default() };
        let results = engines::full(&design).boards.remove(0);
        let plan = |design: &Design, results: &engines::BoardResults| stitch(design, unit, results, ground,
            Some(results.fills[0].zone), mm(5.0), None, None);
        let edit = plan(&design, &results).unwrap();
        let expected: BTreeSet<_> = [-10, -5, 0, 5, 10].into_iter().flat_map(|x|
            [-10, -5, 5, 10].into_iter().map(move |y| P::mm(f64::from(x), f64::from(y))))
            .filter(|p| *p != P::mm(5.0, 5.0)).collect();
        let mut sites = BTreeSet::new();
        for op in &edit.ops {
            let DesignOp::Board { op: BoardOp::Add(Item::Via(v)), .. } = op else { panic!("expected a via") };
            assert!(sites.insert(v.at));
            assert_eq!(v.origin, Origin::Authored);
            assert!(clearance(&segment, &v.shape()) >= mm(0.15));
            for fill in results.fills.iter() {
                let copper = fill.layers[0].set();
                assert!(copper.contains(v.at));
                for ring in copper.rings() {
                    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                        assert!(fab_elec_core::point_clearance(v.at, &Shape::Segment { a, b, w: 0 }) >= v.pad / 2);
                    }
                }
            }
        }
        assert_eq!(sites, expected);
        assert_eq!(edit.label, format!("Stitch GND: {} vias", sites.len()));
        let applied = design.apply_all(&edit.ops, false).unwrap();
        assert!(plan(&design, &results).unwrap_err().contains("refilling"));
        let current = engines::full(&design).boards.remove(0);
        assert!(current.drc.iter().all(|v| results.drc.iter().any(|old| old.id == v.id)), "new DRC: {:?}", current.drc);
        assert!(plan(&design, &current).unwrap_err().contains("already stitched"));
        let mut held = current.clone();
        held.pending.zones.push((held.fills[0].zone, held.generation));
        assert!(plan(&design, &held).unwrap_err().contains("refilling"));
        let [step] = applied.as_slice() else { panic!("one board edit") };
        design.apply_all(&step.inverse(), true).unwrap();
        assert_eq!(design.units[0].board.as_ref().unwrap().content_hash(), before);

        // A signal on an inner layer does not cut either outside pour, but a through via
        // would still hit it. Only the spatial clearance check can reject the centre site.
        let inner = LayerId::inner(1);
        let board = Arc::make_mut(design.units[0].board.as_mut().unwrap());
        let mut layer = board.stackup.layers.iter().find(|l| l.kind == fab_elec_board::StackKind::Copper(LayerId::F_CU)).unwrap().clone();
        layer.kind = fab_elec_board::StackKind::Copper(inner);
        let bottom = board.stackup.layers.iter().position(|l| l.kind == fab_elec_board::StackKind::Copper(LayerId::B_CU)).unwrap();
        board.stackup.layers.insert(bottom, layer);
        board.tracks[0].layer = inner;
        board.reindex();
        let results = engines::full(&design).boards.remove(0);
        assert!(results.fills.iter().all(|f| f.layers[0].set().contains(P::new(0, 0))));
        let edit = plan(&design, &results).unwrap();
        assert_eq!(edit.ops.len(), expected.len());
        for op in edit.ops {
            let DesignOp::Board { op: BoardOp::Add(Item::Via(v)), .. } = op else { panic!("expected a via") };
            assert!(expected.contains(&v.at));
        }
        let board = Arc::make_mut(design.units[0].board.as_mut().unwrap());
        board.zones.pop();
        board.reindex();
        let one_layer = engines::full(&design).boards.remove(0);
        assert!(plan(&design, &one_layer).unwrap_err().contains("no overlap"));
    }

    /// Why: the strip's Place places the selection again; with nothing selected it places what is
    /// not on the board (the tray, a part outside the outline), and with every part on the board
    /// it says so instead of starting a job that has nothing to do.
    #[test]
    fn place_scope_names_the_selection_or_what_is_off_the_board() {
        let mut design = fab_elec_fixtures::ledctl();
        let unit = design.units[0].id;
        // A resistor: an edge part (a connector) may overhang the outline.
        let at = design.units[0].board.as_ref().expect("fixture setup: ledctl has a board").placed.iter()
            .position(|p| p.path == "lamps[0].r").expect("fixture setup: a lamp resistor is placed");
        let first = design.units[0].board.as_ref().expect("the board").placed[at].clone();
        assert_eq!(place_scope(&design, unit, &[first.comp]), Ok(vec![first.comp]), "a selection is placed again by name");
        assert!(place_scope(&design, unit, &[]).is_err(), "with every part on the board inside its outline, Place says so");
        // The panel parts that stand (an LED, a body with a light port) stay, and the strip
        // offers to place them anyway: alone, nothing goes; beside a resistor, the job goes too.
        let comp = |path: &str| design.units[0].circuit.comps.iter().find(|c| c.path == path).map(|c| c.id).expect(path);
        let (led, other) = (comp("lamps[0].d"), comp("lamps[1].d"));
        let press = |design: &Design, selected: &[CompId]| PlacePress::of(design, unit, selected).expect("a selection is a scope");
        let alone = press(&design, &[led, other]);
        assert_eq!((alone.held.as_slice(), alone.send()), (&[led, other][..], false), "only standing panel parts: nothing goes, both are offered");
        let beside = press(&design, &[first.comp, led]);
        assert_eq!((beside.held.as_slice(), beside.send()), (&[led][..], true), "a resistor beside an LED: the job goes, the LED is offered");
        assert!(press(&design, &[first.comp]).held.is_empty(), "a part with no port is never held");
        let board = Arc::make_mut(design.units[0].board.as_mut().expect("fixture setup: ledctl has a board"));
        let outline = board.outline_bbox();
        board.placed[at].at = P::new(outline.max.x + 20_000_000, outline.max.y + 20_000_000);
        board.reindex();
        assert_eq!(place_scope(&design, unit, &[]), Ok(vec![]), "a part outside the outline gives Place work with nothing selected");
        let board = Arc::make_mut(design.units[0].board.as_mut().expect("the board"));
        board.placed.remove(at);
        board.reindex();
        assert_eq!(place_scope(&design, unit, &[]), Ok(vec![]), "a part in the tray gives Place work with nothing selected");
    }

    /// What an edit moves disturbs the labels round where it lands, as the items it names do (E6
    /// S7): a via moved onto another part's reference label, as a drag's answer pushes or carries
    /// one, moves that label, though the edit names only a part far from it.
    #[test]
    fn a_via_an_edit_moves_onto_a_label_moves_that_label() {
        use fab_elec_board::text::text_pose;
        use fab_elec_parts::FpTextKind;
        let design = fab_elec_fixtures::ledctl();
        let unit = design.units.iter().find(|unit| unit.board.is_some()).expect("ledctl has a board");
        let board = unit.board.as_deref().expect("ledctl has a board");
        let via = board.vias.first().expect("fixture setup: ledctl has a via");
        let label_at = |placed: &fab_elec_board::Placed| placed.footprint.texts.iter()
            .find(|fp| fp.visible && fp.kind == FpTextKind::Reference).map(|fp| placed.to_board(text_pose(placed, fp).0));
        let settled = |placed: &fab_elec_board::Placed| label_ops(unit.id, board, &[], &[placed.id]).is_empty();
        let (part, at) = board.placed.iter().filter(|p| !p.locked && settled(p)).find_map(|p| Some((p, label_at(p)?)))
            .expect("fixture setup: a part with a reference label, its labels round it settled");
        let mut by_distance: Vec<_> = board.placed.iter().collect();
        by_distance.sort_by_key(|p| std::cmp::Reverse(p.at.dist2(at)));
        let far = by_distance.into_iter().find(|p| settled(p)).expect("fixture setup: a part far off, its labels settled");
        assert!(!far.bbox().inflate(LABEL_NEAR).intersects(&part.bbox()), "fixture setup: {} is far from {}", far.refdes, part.refdes);
        let ops = [DesignOp::Board { unit: unit.id, op: BoardOp::Move { item: via.id, by: at.sub(via.at) } }];
        let labels = label_ops(unit.id, board, &ops, &[far.id]);
        assert!(labels.iter().any(|op| matches!(op,
            DesignOp::Board { op: BoardOp::SetField { item, field: Field::Label(FpTextKind::Reference, Some(_)) }, .. } if *item == part.id)),
            "the via moved onto {}'s label moves the label: {labels:?}", part.refdes);
    }

    #[test]
    fn placed_part_transforms_and_undo() {
        let mut design = fab_elec_fixtures::ledctl();
        let index = design.units.iter().position(|u| u.board.is_some()).unwrap();
        let unit = design.units[index].id;
        // Keep the three footprints under test and both ends of the LED's track. Other
        // rows of LEDs would only repeat the label-arrangement work on every assertion.
        let paths = ["usb.j", "mcu.dbg", "lamps[0].d"];
        let fixture = Arc::make_mut(design.units[index].board.as_mut().unwrap());
        fixture.placed.retain(|p| paths.contains(&p.path.as_str()) || p.path == "lamps[0].r");
        let led = fixture.placed.iter().find(|p| p.path == paths[2]).unwrap().id;
        fixture.tracks.retain(|t| t.ends.iter().any(|a| a.item() == Some(led)));
        fixture.reindex();
        let board = design.units[index].board.clone().unwrap();
        // Different footprints in increasing X order, a bottom-side header and a routed LED.
        let parts = paths.map(|path|
            board.placed.iter().find(|p| p.path == path).expect("ledctl places the selected part"));
        let ids = parts.map(|p| p.comp);
        let bounds = |part: &Placed| BBox::of_points(
            part.footprint.courtyard.rings().flatten().map(|&point| part.to_board(point)));
        let whole = parts.iter().map(|p| bounds(p)).fold(BBox::EMPTY, BBox::union);
        assert!(!whole.is_empty(), "the fixture supplies physical courtyard edges");
        let apply = |edit: Resolved| {
            let mut changed = design.clone();
            let applied = changed.apply_all(&edit.ops, false).expect("the edit applies through the user's path");
            let after = changed.unit(unit).unwrap().board.clone().unwrap();
            let [step] = applied.as_slice() else { panic!("{} must be one board batch", edit.label) };
            changed.apply_all(&step.inverse(), true).expect("the single inverse applies");
            let restored = Arc::make_mut(changed.units[index].board.as_mut().unwrap());
            restored.generation = board.generation; // undo advances this counter
            assert_eq!(&*restored, &*board, "one undo of {} restores the board, including all reference labels", edit.label);
            after
        };

        let solo = apply(rotate(&design, unit, &ids[..1], Angle::deg(-37.0)).unwrap());
        let p = solo.placed_item(parts[0].id).unwrap();
        assert_eq!(p.at, parts[0].at, "a single rotation keeps the part's own anchor");
        assert_eq!(p.rot, parts[0].rot.add(Angle::deg(-37.0)), "a negative rotation turns clockwise");

        let edit = rotate(&design, unit, &ids, Angle::QUARTER).unwrap();
        assert_eq!(edit.label, format!("Rotate {}, {} (+1)", parts[0].refdes, parts[1].refdes), "the group label names and counts the parts");
        let after = apply(edit);
        let old_track = &board.tracks[0];
        let end = old_track.ends.iter().position(|a| a.item() == Some(parts[2].id)).expect("the LED has an anchored track");
        let Anchor::Pad { placed, pad } = old_track.ends[end] else { panic!("the LED track ends on its pad") };
        let rotated_track = &after.tracks[0];
        let endpoint = if end == 0 { rotated_track.path.start } else { rotated_track.path.end() };
        assert_eq!(rotated_track.ends[end], old_track.ends[end], "rotation retains the LED pad anchor");
        assert_eq!(Some(endpoint), after.placed_item(placed).unwrap().pad_at(pad), "the anchored copper follows the rotated pad");
        let cx = (f64::from(whole.min.x) + f64::from(whole.max.x)) / 2.0;
        let cy = (f64::from(whole.min.y) + f64::from(whole.max.y)) / 2.0;
        for old in parts {
            let new = after.placed_item(old.id).unwrap();
            let expected = P::from_f(cx + cy - f64::from(old.at.y), cy - cx + f64::from(old.at.x));
            assert_eq!(new.at, expected, "{} orbits the centre of the combined courtyards counter-clockwise", old.refdes);
            assert_eq!(new.rot, old.rot.add(Angle::QUARTER), "{} also turns a quarter turn", old.refdes);
        }
        for group in [&ids[1..2], &ids[..]] {
            let flipped = apply(flip(&design, unit, group).unwrap());
            if group.contains(&parts[2].comp) {
                let track = &flipped.tracks[0];
                assert_eq!(track.ends[end], Anchor::Free, "flipping the SMD LED frees its old-layer track end");
                assert!(fab_elec_board::dangling_ends(&flipped, track)[end], "the released SMD track end is Dangling");
            }
            let twice_x = if group.len() == 1 { 2 * parts[1].at.x } else { whole.min.x + whole.max.x };
            for &id in group {
                let old = board.placed_of(id).unwrap();
                let new = flipped.placed_of(id).unwrap();
                assert_eq!(new.side, old.side.flipped(), "{} switches board side", old.refdes);
                for pad in &old.footprint.pads {
                    let was = old.to_board(pad.at);
                    assert_eq!(new.to_board(pad.at), P::new(twice_x - was.x, was.y),
                        "flipping {} mirrors each pad about the selection's vertical axis", old.refdes);
                }
            }
        }
        for edge in [Edge::Left, Edge::CentreY] {
            let after = apply(align(&design, unit, &ids, edge).unwrap());
            for old in parts {
                let new = after.placed_item(old.id).unwrap();
                let b = bounds(new);
                match edge {
                    Edge::Left => assert_eq!((b.min.x, new.at.y), (whole.min.x, old.at.y), "left edges align with only horizontal moves"),
                    Edge::CentreY => assert_eq!((b.center().y, new.at.x), (whole.center().y, old.at.x), "centre lines align with only vertical moves"),
                    _ => unreachable!(),
                }
                assert_eq!((new.rot, new.side), (old.rot, old.side), "alignment preserves each pose's orientation");
            }
        }
        let after = apply(distribute(&design, unit, &[ids[2], ids[0], ids[1]], Axis::X).unwrap());
        let [first, middle, last] = parts.map(|p| after.placed_item(p.id).unwrap());
        assert_eq!((first.at, last.at), (parts[0].at, parts[2].at), "distribution keeps both outer anchors fixed");
        let (a, b, c) = (bounds(first), bounds(middle), bounds(last));
        assert!(((b.min.x - a.max.x) - (c.min.x - b.max.x)).abs() <= 1, "courtyard gaps agree to the nanometre grid");
        assert_eq!((middle.at.y, middle.rot, middle.side), (parts[1].at.y, parts[1].rot, parts[1].side), "distribute x moves only along x");

        assert!(align(&design, unit, &[ids[0], ids[0]], Edge::Top).unwrap_err().contains("two"), "two mentions of one part cannot align");
        assert!(distribute(&design, unit, &ids[..2], Axis::Y).unwrap_err().contains("three"), "distribution needs three distinct parts");
        assert!(rotate(&design, unit, &ids, Angle::deg(360.0)).unwrap_err().contains("nothing"), "a whole turn creates no undo step");
        let mutable = Arc::make_mut(design.units[index].board.as_mut().unwrap());
        mutable.placed.iter_mut().find(|p| p.comp == ids[1]).unwrap().locked = true;
        assert_eq!(flip(&design, unit, &ids).unwrap_err(), format!("{} is locked", parts[1].refdes), "one locked part refuses the whole selection");
        design.apply(&DesignOp::Board { unit, op: BoardOp::Remove(parts[0].id) }, false).unwrap();
        assert_eq!(rotate(&design, unit, &ids[..1], Angle::QUARTER).unwrap_err(), format!("{} is not placed", parts[0].refdes), "an unplaced part is named");

        // A non-cardinal placement on the nm grid: the distant pad distinguishes adjacent
        // micro-degree rotations, and the near pad lies on a half-nanometre rounding boundary.
        let board = Arc::make_mut(design.units[index].board.as_mut().unwrap());
        let part = board.placed.iter_mut().find(|p| p.comp == ids[2]).unwrap();
        part.at = P::ZERO;
        part.rot = Angle::deg(30.0);
        part.side = Side::Top;
        let pads = &mut Arc::make_mut(&mut part.footprint).pads;
        pads[0].at = P::new(0, 1_000_001);
        pads[1].at = P::new(100_000_000, 0);
        let pad_centres = |p: &Placed| [0, 1].map(|i| p.pad_at(fab_elec_core::PadIx(i)).unwrap());
        let mirrored = pad_centres(part).map(|p| p.mirrored_x(0));
        let edit = flip(&design, unit, &ids[2..]).expect("a 30-degree placement can flip about its anchor");
        design.apply_all(&edit.ops, false).unwrap();
        let flipped = design.unit(unit).unwrap().board.as_ref().unwrap().placed_of(ids[2]).unwrap();
        for (actual, expected) in pad_centres(flipped).into_iter().zip(mirrored) {
            assert!(actual.x.abs_diff(expected.x) <= 1 && actual.y.abs_diff(expected.y) <= 1,
                "30-degree pad positions round independently to the nm grid: {actual:?} must be within 1 nm per axis of {expected:?}");
        }
    }

    #[test]
    fn clear_routes_takes_the_boards_own_unlocked_copper_in_one_step() {
        let mut design = fab_elec_fixtures::ledctl();
        let unit_index = design.units.iter().position(|unit| unit.board.is_some()).unwrap();
        let unit = design.units[unit_index].id;
        let (locked, block, kept_net) = {
            let board = Arc::make_mut(design.units[unit_index].board.as_mut().unwrap());
            assert!(board.tracks.len() >= 3, "fixture setup: ledctl has routed copper");
            board.tracks[0].locked = true;
            board.tracks[1].origin = Origin::Block { block: BlockId(1), detached: false };
            board.tracks[2].origin = Origin::Solved { by: SolverId(0x0101) };
            (board.tracks[0].id, board.tracks[1].id, board.tracks[2].net)
        };
        let board = design.units[unit_index].board.clone().unwrap();
        assert!(has_clearable_routes(&board), "authored and solved copper is there to clear");

        let plan = clear_routes(&design, unit, None).expect("a routed board has routes to clear");
        assert_eq!(plan.label, "Clear routes", "the whole board's clear says so");
        let removed: Vec<ItemId> = plan.ops.iter().map(|op| match op {
            DesignOp::Board { unit: target, op: BoardOp::Remove(id) } if *target == unit => *id,
            other => panic!("clearing only removes items of its board: {other:?}"),
        }).collect();
        let tracks = board.tracks.len() - 2;
        assert_eq!(removed.len(), tracks + board.vias.len(), "every track but the locked and the block's, and every via, once");
        assert!(!removed.contains(&locked) && !removed.contains(&block), "locked copper and a block's copper stay");
        let first_via = removed.iter().position(|id| board.vias.iter().any(|via| via.id == *id)).unwrap_or(removed.len());
        assert!(removed[..first_via].iter().all(|id| board.tracks.iter().any(|t| t.id == *id)), "tracks go before the vias they end on");

        let mut cleared = design.clone();
        cleared.apply_all(&plan.ops, false).expect("clearing applies through the non-host path");
        let after = cleared.unit(unit).unwrap().board.as_ref().unwrap();
        assert_eq!(after.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), vec![locked, block], "only the kept copper is left");
        assert!(after.vias.is_empty() && after.placed.len() == board.placed.len() && after.zones.len() == board.zones.len(),
            "vias go; parts and pours stay");
        assert!(!has_clearable_routes(after), "nothing is left to clear");
        assert_eq!(clear_routes(&cleared, unit, None).unwrap_err(), "no routes to clear", "a cleared board says there is nothing to clear");

        let one = clear_routes(&design, unit, Some(&[kept_net])).expect("the net has copper of its own");
        assert_eq!(one.label, format!("Clear the {} routes", net_name(&board, kept_net)), "a one-net clear names its net");
        assert!(one.ops.iter().all(|op| match op {
            DesignOp::Board { op: BoardOp::Remove(id), .. } => board.tracks.iter().find(|t| t.id == *id).map(|t| t.net)
                .or_else(|| board.vias.iter().find(|v| v.id == *id).map(|v| v.net)) == Some(kept_net),
            _ => false,
        }), "a clear of named nets touches only their copper");
    }

    #[test]
    fn delete_and_pour_plans() {
        let design = fab_elec_fixtures::ledctl();
        let unit_index = design.units.iter().position(|unit| unit.board.is_some()).unwrap();
        let unit = design.units[unit_index].id;
        let board = design.units[unit_index].board.as_ref().unwrap();
        let track = &board.tracks[0];
        let placed = &board.placed[0];

        let plan = delete(&design, unit, track.id).expect("an authored track has a delete plan");
        assert_eq!(plan.ops, vec![DesignOp::Board { unit, op: BoardOp::Remove(track.id) }], "track deletion is exactly one remove of that item");
        assert_eq!(plan.label, format!("Delete the {} track", board.nets[track.net.0 as usize].name), "track deletion names its net");
        let mut edited = design.clone();
        edited.apply_all(&plan.ops, false).expect("track deletion applies through the non-host path");
        assert!(edited.unit(unit).unwrap().board.as_ref().unwrap().item(track.id).is_none(), "track deletion removes the item");

        let plan = delete(&design, unit, placed.id).expect("a placed part has an unplace plan");
        assert_eq!(plan.label, format!("Unplace {}", placed.refdes), "unplacing names the part's refdes");
        edited.apply_all(&plan.ops, false).expect("unplacing applies through the non-host path");
        assert!(crate::board::tray::unplaced(&edited, unit).iter().any(|part| part.comp == placed.comp), "unplacing returns the component to the tray");

        let mut guarded = design.clone();
        {
            let board = Arc::make_mut(guarded.units[unit_index].board.as_mut().unwrap());
            board.tracks[0].locked = true;
            board.tracks[0].origin = Origin::Block { block: BlockId(1), detached: false };
        }
        assert!(delete(&guarded, unit, track.id).unwrap_err().contains("is locked: unlock it"), "a locked track requires unlocking before origin checks");
        for (origin, why) in [
            (Origin::Block { block: BlockId(1), detached: false }, "is part of block"),
            (Origin::Derived { from: FeatureRef::Outline(unit) }, "at its source"),
        ] {
            let board = Arc::make_mut(guarded.units[unit_index].board.as_mut().unwrap());
            board.tracks[0].locked = false;
            board.tracks[0].origin = origin;
            assert!(delete(&guarded, unit, track.id).unwrap_err().contains(why), "the track's origin says '{why}'");
        }
        // Nothing reaches a block item's Detach yet, so its refusal names no action.
        Arc::make_mut(guarded.units[unit_index].board.as_mut().unwrap()).tracks[0].origin = Origin::Block { block: BlockId(1), detached: false };
        assert!(!delete(&guarded, unit, track.id).unwrap_err().contains("detach"), "a block item's refusal points at no unreachable Detach");
        // Copper the router laid is deleted directly, through the person's (non-host) path.
        Arc::make_mut(guarded.units[unit_index].board.as_mut().unwrap()).tracks[0].origin = Origin::Solved { by: SolverId(0x0101) };
        let plan = delete(&guarded, unit, track.id).expect("the router's copper has a delete plan");
        assert_eq!(plan.ops, vec![DesignOp::Board { unit, op: BoardOp::Remove(track.id) }], "the router's track is deleted by one remove");
        let mut edited = guarded.clone();
        edited.apply_all(&plan.ops, false).expect("deleting the router's copper applies through the non-host path");
        assert!(edited.unit(unit).unwrap().board.as_ref().unwrap().item(track.id).is_none(), "the router's track is gone");
        assert_eq!(delete(&design, unit, ItemId(board.next_item)).unwrap_err(), "nothing to delete here", "a missing item has nothing to delete");

        let gnd = design.units[unit_index].circuit.nets.iter().find(|net| net.name == "GND").unwrap().id;
        assert_eq!(ground_net(&design, unit), Some(gnd), "ledctl's ground net is GND");
        let mut poured = design.clone();
        {
            let board = Arc::make_mut(poured.units[unit_index].board.as_mut().unwrap());
            // The fixture already pours GND on both copper layers; make room for the new pour.
            board.zones.retain(|zone| !(zone.net == Some(gnd) && zone.area == Area::Board && zone.layers.has(LayerId::B_CU)));
            board.reindex();
        }
        let plan = pour(&poured, unit, None, LayerId::B_CU).expect("back copper accepts a new ground pour");
        let [DesignOp::Board { unit: target, op: BoardOp::Add(Item::Zone(zone)) }] = plan.ops.as_slice() else {
            panic!("pouring produces exactly one zone add");
        };
        assert_eq!(*target, unit, "the pour targets the requested board");
        assert_eq!(zone.id, ItemId(board.next_item), "the pour uses the next item id");
        assert_eq!(zone.area, Area::Board, "the pour covers the whole board");
        assert_eq!(zone.layers, LayerSet::one(LayerId::B_CU), "the pour uses only back copper");
        assert_eq!(zone.net, Some(gnd), "an implicit net pours GND");
        assert_eq!(zone.name, "GND", "the zone takes its net's name");
        assert_eq!(zone.priority, 0, "the board-wide pour has lowest priority");
        assert_eq!(zone.settings, ZoneSettings::default(), "the pour uses default settings");
        assert!(!zone.locked, "the new pour is unlocked");
        assert_eq!(zone.origin, Origin::Authored, "the new pour is authored");
        assert_eq!(plan.label, format!("Pour GND on {}", LayerId::B_CU.name()), "the pour label names its net and layer");
        poured.apply_all(&plan.ops, false).expect("pouring applies through the non-host path");
        assert!(pour(&poured, unit, None, LayerId::B_CU).unwrap_err().contains("is already poured on"), "a second whole-board pour on the same net and layer is rejected");
        assert_eq!(pour(&design, unit, None, LayerId::F_SILK).unwrap_err(), format!("{} is not a copper layer: pour on copper", LayerId::F_SILK.name()), "silk requires choosing a copper layer");
        let signal = board.tracks.iter().map(|t| t.net).find(|n| *n != gnd).expect("ledctl has a signal track");
        assert!(pour(&design, unit, Some(signal), LayerId::F_CU).unwrap_err().ends_with("is poured with GND: delete that pour first"), "a layer another net pours whole is refused, with no free layer");
        // `poured` now pours GND over the whole board on B.Cu alone (the pour applied above).
        assert!(pour(&poured, unit, Some(signal), LayerId::B_CU).unwrap_err().contains(&format!("make {} active", LayerId::F_CU.name())), "the refusal names the free copper layer");
        let plan = pour(&poured, unit, Some(signal), LayerId::F_CU).expect("a free layer takes a signal pour");
        assert_eq!(plan.ops.len(), 1, "with no other zone on the layer, the pour is the only op");
        {
            // GND over a patch of B.Cu instead of the whole board, still at priority 0.
            let board = Arc::make_mut(poured.units[unit_index].board.as_mut().unwrap());
            let zone = board.zones.iter_mut().find(|zone| zone.net == Some(gnd)).unwrap();
            zone.area = Area::Poly(PolySet::rect(BBox::new(P::mm(1.0, 1.0), P::mm(5.0, 5.0))));
            board.reindex();
        }
        let plan = pour(&poured, unit, Some(signal), LayerId::B_CU).expect("a patch of another net leaves the layer free to pour");
        let zones = poured.unit(unit).unwrap().board.as_ref().unwrap().zones.len();
        let raised: Vec<u16> = plan.ops.iter().filter_map(|op| match op {
            DesignOp::Board { op: BoardOp::SetField { field: Field::Priority(p), .. }, .. } => Some(*p),
            _ => None,
        }).collect();
        assert_eq!(raised, vec![1; zones], "a zone of another net at priority 0 on the layer raises every zone from 0 to 1, their order kept");
        assert!(matches!(plan.ops.last(), Some(DesignOp::Board { op: BoardOp::Add(Item::Zone(zone)), .. }) if zone.priority == 0), "the new pour comes last, at priority 0, below the patch");

        let circuit = Arc::make_mut(&mut guarded.units[unit_index].circuit);
        for net in &mut circuit.nets {
            net.kind = NetKind::Signal;
        }
        assert_eq!(pour(&guarded, unit, None, LayerId::B_CU).unwrap_err(), "no net to pour: point at copper, or give the circuit a ground net", "a circuit without ground needs an explicit pour net");
    }
