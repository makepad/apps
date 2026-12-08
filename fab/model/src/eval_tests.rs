    use super::*;
    use fab_paint_field::strokes::BRICK;
    use fab_paint_field::{Program, StrokeOp, StrokeSwatch, Strokes};

    fn paint(log: &Strokes, red: f32) -> PartPaint {
        let program = Arc::new(Program::default().with_strokes_on_top("a.strokes", Arc::new(log.clone()), Arc::new(vec![1])));
        let colors = vec![
            fab_plate::paint::PaintColor { rgb: [1.0; 3], color: None, filament: None, nozzle: None },
            fab_plate::paint::PaintColor { rgb: [red, 0.0, 0.0], color: Some("red".into()), filament: None, nozzle: None },
        ];
        PartPaint { program, colors, settings: Default::default(), to_printer: IDENTITY3, from_printer: IDENTITY3, stretch: 1.0, seen: None, clay: None }
    }

    /// Coloured clay paints over the program: its swatch's slot where it covers, a blend with
    /// what lies under across the fillet, and never a distance that lets a slicer pass it by.
    #[test]
    fn coloured_clay_paints_its_nearest_slot_at_distance_zero() {
        use makepad_csg_graph::{SdfNode, SdfShape};
        let mut log = Strokes::new();
        let slot = log.slot_for(StrokeSwatch { rgb: [0.9, 0.02, 0.02], filament: None });
        log.push_colored(StrokeOp::ClayAdd, 1.0, 1.0, Some(slot), &[[0.0, 0.0, 2.0]]);
        let shape = SdfShape { root: SdfNode::Box { size: [4.0; 3], radius: 0.0 }, min: [-2.0; 3], max: [2.0; 3], materials: vec![] };
        let plain = paint(&Strokes::new(), 1.0);
        assert!(ClayPaint::of(&shape, &plain.colors).is_none(), "a part with no clay has none to read");
        let shape = shape.sculpted(Arc::new(log));
        let clay = ClayPaint::of(&shape, &plain.colors).expect("the clay holds colour");
        let painted = PartPaint { clay: Some(clay), ..plain.clone() };
        // The ball's top is the red slot, whole; far off the clay the program answers.
        let top = painted.sample_at([0.0, 0.0, 3.0]);
        assert_eq!((top.slot, top.dist, top.mix), (1, 0.0, None));
        assert_eq!(painted.slot_at([0.0, 0.0, 3.0]), 1);
        let (far, under) = (painted.sample_at([0.0, 0.0, 30.0]), plain.sample_at([0.0, 0.0, 30.0]));
        assert!(far.slot == under.slot && far.mix == under.mix && far.dist > 0.0 && far.dist <= under.dist, "{far:?} against {under:?}");
        // Along the box's top the fillet blends the two, the larger share the slot.
        let along: Vec<_> = (0..40).map(|i| painted.sample_at([0.5 + 0.05 * i as f64, 0.0, 2.0])).collect();
        assert!(along.iter().any(|s| s.slot == 1 && s.mix.is_some_and(|(other, share)| other == 0 && share > 0.0 && share <= 0.5)), "{along:?}");
        assert!(along.iter().any(|s| s.slot == 0 && s.mix.is_some_and(|(other, share)| other == 1 && share > 0.0 && share < 0.5)), "{along:?}");
        assert!(along.iter().all(|s| s.dist == 0.0 || s.slot == 0), "a painted point is at distance 0: {along:?}");
        // The views show the clay's own colour there, and the part's elsewhere.
        let shown = painted.shown_at(&[[0.0, 0.0, 3.0], [0.0, 0.0, 30.0]]);
        assert!(shown[0][0] > 0.85 && shown[0][1] < 0.05 && shown[1] == [1.0; 3], "{shown:?}");
    }

    /// A paint stroke drawn on a strokes layer changes the paint only near it: outside the
    /// heights [`PartPaint::changed_since`] gives, every sample (slot and distance) is the old
    /// paint's.
    /// A display recolour preserves the sliced regions.
    #[test]
    fn a_paint_stroke_changes_the_paint_near_it_only() {
        let mut log = Strokes::new();
        let slot = log.slot_for(StrokeSwatch { rgb: [1.0, 0.0, 0.0], filament: None });
        log.push(StrokeOp::Paint { slot }, 1.0, 1.0, &[[0.0, 0.0, 2.0], [4.0, 0.0, 2.0]]);
        let old = paint(&log, 1.0);
        log.push(StrokeOp::Paint { slot }, 1.0, 1.0, &[[0.0, 0.0, 20.0], [4.0, 0.0, 20.0]]);
        let new = paint(&log, 1.0);
        let heights = new.changed_since(&old).expect("a stroke changes the paint locally");
        let inside = |q: [f64; 3]| heights.iter().any(|&(a, b)| q[2] >= a && q[2] <= b);
        let on = [2.0, 0.0, 20.0];
        assert!(inside(on) && new.sample_at(on).slot != old.sample_at(on).slot, "the new stroke paints");
        let (lo, hi) = heights.iter().fold((f64::MAX, f64::MIN), |(a, b), &(lo, hi)| (a.min(lo), b.max(hi)));
        assert!(lo >= 20.0 - 1.0 - 3.0 * BRICK && hi <= 20.0 + 1.0 + 3.0 * BRICK, "the change reaches z {lo}..{hi}");
        let mut outside = 0;
        for i in -20..=30 {
            for j in -20..=20 {
                for k in -5..=70 {
                    let q = [i as f64 * 0.4, j as f64 * 0.4, k as f64 * 0.4];
                    if inside(q) {
                        continue;
                    }
                    outside += 1;
                    let (a, b) = (new.sample_at(q), old.sample_at(q));
                    assert!(a.slot == b.slot && a.dist.to_bits() == b.dist.to_bits(), "{q:?}: {a:?} against {b:?}");
                }
            }
        }
        assert!(outside > 10_000, "{outside} samples outside the change");
        assert_eq!(paint(&log, 0.5).changed_since(&new), Some(Vec::new()), "display RGB changes no printed region");
    }

    /// A pattern grown anew in a boxed region (another seed) changes the paint only in that box:
    /// outside the heights [`PartPaint::changed_since`] gives (the box's, at a slab's top), every
    /// sample is the old paint's, and a whole-part pattern's change is anywhere.
    #[test]
    fn a_regrown_pattern_changes_the_paint_in_its_region_only() {
        use fab_paint_field::pattern::{band::{each, Surface}, live, Spec};
        use fab_paint_field::{Channel, Layer, Mix, MixField, Op, Region};
        let half = [20.0, 20.0, 20.0];
        let distance = each(move |p: [f64; 3]| {
            let q: [f64; 3] = std::array::from_fn(|k| (p[k] - half[k]).abs() - half[k]);
            let out = q.map(|v| v.max(0.0));
            (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt() + q[0].max(q[1]).max(q[2]).min(0.0)
        });
        let surface = Surface { distance, clearance: makepad_csg_sdf::Clearance::uniform(1.0), bounds: ([0.0; 3], [40.0; 3]), key: 7 };
        let fan = |n: usize, f: &(dyn Fn(usize) + Sync)| makepad_fab_slicer::par::fan(n, f);
        let grown = |seed: f64| {
            let spec = Spec::new(Some("spots"), &[("scale", 4.0), ("seed", seed), ("steps", 600.0)]).unwrap();
            live::resolve(&spec, 7, 0, &|| Some(surface.clone()), true, &fan, &|| false)
        };
        use makepad_csg_sdf::SdfNode;
        let corner = SdfNode::Transform { at: [10.0, 10.0, 40.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: [12.0, 12.0, 12.0], radius: 0.0 }) };
        let paint = |region: Region, seed: f64| {
            let mix = Mix { field: MixField::Pattern(grown(seed)), per_mm: 1.0, slots: vec![1, 2], sharp: 1.0, balance: 0.0 };
            let program = Arc::new(fab_paint_field::Program::new(vec![Layer { region, op: Op::Mix { channel: Channel::Color, mix: Arc::new(mix) } }]));
            let colors = vec![
                fab_plate::paint::PaintColor { rgb: [1.0; 3], color: None, filament: None, nozzle: None },
                fab_plate::paint::PaintColor { rgb: [0.1, 0.6, 0.6], color: Some("teal".into()), filament: None, nozzle: None },
                fab_plate::paint::PaintColor { rgb: [0.1, 0.1, 0.1], color: Some("dark".into()), filament: None, nozzle: None },
            ];
            PartPaint { program, colors, settings: Default::default(), to_printer: IDENTITY3, from_printer: IDENTITY3, stretch: 1.0, seen: None, clay: None }
        };
        let field = || Region::Field { node: corner.clone(), grow: 0.0 };
        let (old, new) = (paint(field(), 1.0), paint(field(), 2.0));
        let heights = new.changed_since(&old).expect("a pattern in a box changes the paint in it");
        let inside = |q: [f64; 3]| heights.iter().any(|&(a, b)| q[2] >= a && q[2] <= b);
        let (mut outside, mut moved) = (0, 0);
        for i in 0..=100 {
            for j in 0..=100 {
                for k in [0.0, 0.3, 3.0, 10.0, 20.0, 39.7, 40.0] {
                    let q = [i as f64 * 0.4, j as f64 * 0.4, k];
                    let (a, b) = (new.sample_at(q), old.sample_at(q));
                    if inside(q) {
                        moved += (a.slot != b.slot) as usize;
                        continue;
                    }
                    outside += 1;
                    assert!(a.slot == b.slot && a.dist.to_bits() == b.dist.to_bits(), "{q:?}: {a:?} against {b:?}");
                }
            }
        }
        assert!(outside > 20_000 && moved > 50, "{outside} samples outside the change, {moved} inside it moved");
        assert!(paint(Region::All, 2.0).changed_since(&paint(Region::All, 1.0)).is_none(), "a whole-part pattern changes anywhere");
    }

    /// A stem standing on a foot with a bead `bead` mm round on it, along z: features 1, 2 and 3
    /// (foot, stem, bead) filled in order with slots `fills`.
    fn stem_paint(bead: f64, fills: &[(u32, u8)]) -> PartPaint {
        use fab_paint_field::operand::Body;
        use fab_paint_field::{Channel, Layer, Op, Region};
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let at = |z: f64, n: SdfNode| SdfNode::Transform { at: [0.0, 0.0, z], rotate: [0.0; 3], scale: 1.0, of: Box::new(n) };
        let id = |id: u32, n: SdfNode| SdfNode::Id { id, of: Box::new(n) };
        let root = SdfNode::Combine {
            op: SdfOp::Union,
            blend: 1.0,
            of: vec![
                id(1, at(2.0, SdfNode::Box { size: [16.0, 16.0, 4.0], radius: 0.0 })),
                id(2, at(40.0, SdfNode::Box { size: [6.0, 6.0, 80.0], radius: 0.0 })),
                id(3, at(40.0, SdfNode::Sphere { radius: bead })),
            ],
        };
        let body = Body::new(&root);
        let fill = |&(tag, slot): &(u32, u8)| Layer { region: Region::Operand(Arc::new(vec![body.operand(tag).expect("tagged")])), op: Op::Paint { channel: Channel::Color, slot } };
        let program = Arc::new(fab_paint_field::Program::new(fills.iter().map(fill).collect()));
        let colour = |rgb: [f32; 3], name: &str| fab_plate::paint::PaintColor { rgb, color: Some(name.into()), filament: None, nozzle: None };
        let colors = vec![fab_plate::paint::PaintColor { rgb: [1.0; 3], color: None, filament: None, nozzle: None }, colour([0.9, 0.7, 0.1], "amber"), colour([0.1, 0.3, 0.8], "blue")];
        PartPaint { program, colors, settings: Default::default(), to_printer: IDENTITY3, from_printer: IDENTITY3, stretch: 1.0, seen: None, clay: None }
    }

    /// The heights `new` gives against `old` ([`PartPaint::changed_since`]), after checking they
    /// keep within `reach` and that round the stem every sample past them (slot and distance) is
    /// the old paint's; how many samples are past them, and how many within them changed slot.
    fn alike_past_the_heights(new: &PartPaint, old: &PartPaint, reach: (f64, f64)) -> (usize, usize) {
        let heights = new.changed_since(old).expect("a change with bounds");
        let (lo, hi) = heights.iter().fold((f64::MAX, f64::MIN), |(a, b), &(lo, hi)| (a.min(lo), b.max(hi)));
        assert!(lo >= reach.0 && hi <= reach.1, "the change reaches z {lo:.1}..{hi:.1}");
        let inside = |q: [f64; 3]| heights.iter().any(|&(a, b)| q[2] >= a && q[2] <= b);
        let (mut outside, mut moved) = (0, 0);
        for i in -15..=15 {
            for j in -15..=15 {
                for k in -3..=137 {
                    let q = [i as f64 * 0.6, j as f64 * 0.6, k as f64 * 0.6];
                    let (a, b) = (new.sample_at(q), old.sample_at(q));
                    if inside(q) {
                        moved += usize::from(a.slot != b.slot);
                        continue;
                    }
                    outside += 1;
                    assert!(a.slot == b.slot && a.dist.to_bits() == b.dist.to_bits(), "{q:?}: {a:?} against {b:?}");
                }
            }
        }
        (outside, moved)
    }

    /// A feature's field an edit moves changes its part's feature fills round it only: a bead
    /// grown on a stem repaints the bead's fill and the stem's near the bead, the foot's not at
    /// all, and outside the heights [`PartPaint::changed_since`] gives every sample (slot and
    /// distance) is the old paint's: the layers well below and above the bead print as before.
    #[test]
    fn a_feature_grown_on_its_part_changes_the_fills_round_it_only() {
        let fills = [(1, 1), (2, 2), (3, 1)];
        let (outside, moved) = alike_past_the_heights(&stem_paint(4.5, &fills), &stem_paint(4.0, &fills), (8.0, 72.0));
        assert!(outside > 25_000 && moved > 50, "{outside} samples outside the change, {moved} inside it moved");
    }

    /// A fill added between others, or taken away, changes the paint in its own box only: the
    /// layers before and after it pair as they were, and past the heights
    /// [`PartPaint::changed_since`] gives every sample (slot and distance) is the old paint's.
    #[test]
    fn a_fill_added_between_others_changes_the_paint_in_its_box_only() {
        let (was, now) = (stem_paint(4.0, &[(1, 1), (2, 2)]), stem_paint(4.0, &[(1, 1), (3, 1), (2, 2)]));
        for (new, old, what) in [(&now, &was, "added"), (&was, &now, "taken away")] {
            let (outside, moved) = alike_past_the_heights(new, old, (8.0, 72.0));
            assert!(outside > 25_000 && moved > 50, "a fill {what}: {outside} samples outside the change, {moved} inside it moved");
        }
        let (ahead, after) = (stem_paint(4.0, &[(3, 1), (1, 1), (2, 2)]), stem_paint(4.0, &[(1, 1), (2, 2), (3, 1)]));
        for (new, what) in [(&ahead, "ahead of the others"), (&after, "after them")] {
            let (outside, _) = alike_past_the_heights(new, &was, (8.0, 72.0));
            assert!(outside > 25_000, "a fill {what}: {outside} samples outside the change");
        }
    }
