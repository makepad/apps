//! The direct plate edits ([`PartAction`]). Moves, turns, scales and drops are
//! [`PartMove`]s for `ModelHost::place`, the one edit path the headset shares; the rest
//! (name, filament, nozzle, settings, arrange, duplicate, delete, add) are changes of the
//! project: an object's placement, a script placed again or taken away, a new object
//! script. Either way an edit is one undo step, and none of them touches a script's code.

use fab::api::{PartAction, PlateInfo};
use fab_ai::PartMove;
use fab_model::eval::{free_spot, no_room, spot_reached, Evaluated};
use fab_model::program::{split_id, split_link, Compiled};
use fab_model::project::ColorDef;
use fab_model::{script_file, Change, PlaceArg};

/// A print colour as the project holds it (an implicit one made explicit as it shows).
pub fn color_def(ev: &Evaluated, name: &str) -> ColorDef {
    match ev.colors.iter().find(|c| c.name == name) {
        Some(c) => ColorDef { name: name.into(), rgb: c.rgb.map(fab_model::program::color_srgb), at: c.at.clone(), material: c.material.clone() },
        None => ColorDef::new(name),
    }
}

/// `def` printing from this tray on `printer` (its place there saved, others kept).
pub fn saved_at(mut def: ColorDef, printer: &str, side: &str, tray: &str) -> ColorDef {
    def.at.retain(|a| a.printer != printer);
    def.at.push(fab_plate::PrintColorAt { printer: printer.into(), side: side.into(), tray: tray.into() });
    def
}

/// A colour name no print colour has yet ("Colour 3").
pub fn new_color_name(ev: &Evaluated) -> String {
    (1..).map(|i| format!("Colour {i}")).find(|n| !ev.colors.iter().any(|c| c.name == *n)).unwrap()
}

/// The colour `AssignTray` prints in, saved at its tray: the given one, or a new one.
pub fn tray_color(ev: &Evaluated, color: &Option<String>, printer: &str, side: &str, tray: &str) -> (String, Change) {
    let name = color.clone().unwrap_or_else(|| new_color_name(ev));
    let def = saved_at(color_def(ev, &name), printer, side, tray);
    (name.clone(), Change::Color { name, set: Some(def) })
}

/// A move of `object` by a turn about Z (degrees) and a uniform scale, both
/// about `c`, then a shift by `by` (mm).
fn delta(c: [f64; 3], turn_deg: f64, k: f64, by: [f64; 2]) -> [[f64; 4]; 3] {
    let (s, co) = turn_deg.to_radians().sin_cos();
    let r = [[co * k, -s * k, 0.0], [s * k, co * k, 0.0], [0.0, 0.0, k]];
    let row = |i: usize, shift: f64| [r[i][0], r[i][1], r[i][2], c[i] - (r[i][0] * c[0] + r[i][1] * c[1] + r[i][2] * c[2]) + shift];
    [row(0, by[0]), row(1, by[1]), row(2, 0.0)]
}

/// Where placed part `i`'s model origin sits on the plate (mm).
fn origin(ev: &Evaluated, i: usize) -> Option<[f64; 3]> {
    ev.placed_frame(i).map(|f| [f[0][3], f[1][3], f[2][3]])
}

/// Placed part `i` linked to the host's own geometry (`m.link`, a board's `board:<name>`) with that
/// geometry's frame of the same name: the key and the frame on the plate (mm), where the host
/// draws its geometry in place of the part's own mesh. An insert keeps its link and frame on the
/// plate; a printed part's frame is its object's. O(objects) for a linked printed part, O(1) else.
pub fn linked_place(ev: &Evaluated, i: usize) -> Option<(&str, [[f64; 4]; 3])> {
    let (key, (name, frame), to_plate) = match i.checked_sub(ev.plate.parts.len()) {
        Some(k) => {
            let e = ev.plate.excluded.get(k)?;
            (e.link.as_deref()?, e.frame.as_ref()?, &e.model_to_plate)
        }
        None => {
            let p = &ev.plate.parts[i];
            let key = p.link.as_deref()?;
            (key, ev.objects.iter().find(|o| o.name == p.object)?.frame.as_ref()?, ev.model_to_plate.get(i)?)
        }
    };
    (key == name).then(|| (key, fab_model::weave::compose(to_plate, frame)))
}

/// The plate moves of an edit (`None`: not a move, or handled by [`edits`] when Z is preserved).
pub fn moves(ev: &Evaluated, action: &PartAction, modeling: bool) -> Option<Vec<PartMove>> {
    let part = |object: &str| ev.plate.placed_parts().position(|p| p.object == object);
    match action {
        // Where it is is its origin (what its `at` places), and it turns and scales about that.
        // Explicit 3D Z moves (Design view, `z: Some(_)`) go through `edits` to preserve `drop: false`.
        PartAction::Place { object, at, z: None, rotate } => {
            let i = part(object)?;
            let o = origin(ev, i)?;
            let now = ev.placed_handles(i).map(|h| h.rotate[2]).unwrap_or(0.0);
            Some(vec![PartMove { object: object.clone(), delta: delta(o, rotate - now, 1.0, [at[0] - o[0], at[1] - o[1]]) }])
        }
        PartAction::LayFlat { object, normal } => Some(vec![fab_ai::lay_flat_move(ev, object, *normal)?]),
        PartAction::Tilt { object, axis, deg, pivot } => {
            let i = part(object)?;
            // In Design view, rotating an object keeps its 3D pose (`drop: false`) instead of
            // snapping back down onto the floor; in Print view, dropped parts stay on the bed.
            if modeling || ev.placed_handles(i).is_some_and(|h| !h.drop) {
                return None;
            }
            let c = pivot.unwrap_or_else(|| ev.plate.placed_part(i).map(|p| p.bounds().center()).unwrap_or([0.0; 3]));
            let (s, co) = deg.to_radians().sin_cos();
            let r = if *axis == 0 { [[1.0, 0.0, 0.0], [0.0, co, -s], [0.0, s, co]] } else { [[co, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, co]] };
            let row = |i: usize| [r[i][0], r[i][1], r[i][2], c[i] - (r[i][0] * c[0] + r[i][1] * c[1] + r[i][2] * c[2])];
            Some(vec![PartMove { object: object.clone(), delta: [row(0), row(1), row(2)] }])
        }
        _ => None,
    }
}

/// Try beside the whole source instance with a 10 mm gap, then use the model's
/// free-spot search, either where every nozzle its colours print with reaches (None: no such
/// instance; an error: no spot there fits it). Clone/Copy anchor their first emitted object,
/// not the group centre.
fn duplicate_at(c: &Compiled, ev: &Evaluated, object: &str) -> Result<Option<[f64; 2]>, String> {
    let Some((inst, _)) = c.object(object) else { return Ok(None) };
    let of_instance: Vec<usize> = ev.plate.placed_parts().enumerate().filter(|(_, p)| split_id(&p.object).is_some_and(|(i, _)| i == inst.name)).map(|(i, _)| i).collect();
    let mut bounds = of_instance.iter().filter_map(|&i| ev.plate.placed_part(i)).map(|p| p.bounds());
    let Some(first) = bounds.next() else { return Ok(None) };
    let (mut lo, mut hi) = (first.min, first.max);
    for b in bounds {
        for k in 0..3 {
            lo[k] = lo[k].min(b.min[k]);
            hi[k] = hi[k].max(b.max[k]);
        }
    }
    let (size, height) = ([hi[0] - lo[0], hi[1] - lo[1]], hi[2] - lo[2]);
    let centre = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let beside = [hi[0] + 10.0 + size[0] * 0.5, centre[1]];
    let clear = ev.plate.placed_parts().all(|p| {
        let b = p.bounds();
        beside[0] + size[0] * 0.5 + 10.0 <= b.min[0]
            || beside[0] - size[0] * 0.5 - 10.0 >= b.max[0]
            || beside[1] + size[1] * 0.5 + 10.0 <= b.min[1]
            || beside[1] - size[1] * 0.5 - 10.0 >= b.max[1]
    });
    let colours: Vec<&str> = of_instance.iter().flat_map(|&i| ev.part_colours(i)).collect();
    let nozzles = ev.nozzles_for(&colours);
    let spot = match (clear && spot_reached(ev, beside, size, height, &nozzles)).then_some(beside).or_else(|| free_spot(ev, size, height, &nozzles)) {
        Some(spot) => spot,
        None => return Err(no_room(&ev.machine, &inst.name, size, &nozzles)),
    };
    // The first object's `at` is where its model origin sits: the whole instance shifts from
    // its centre to the spot.
    let anchor = inst.placed.first().and_then(|placed| {
        let id = fab_model::program::part_id(&inst.name, &inst.script.program.solids[placed.solid].id);
        let i = ev.plate.placed_parts().position(|p| p.object == id)?;
        ev.placed_frame(i).map(|f| [f[0][3], f[1][3]])
    }).unwrap_or([centre[0], centre[1]]);
    Ok(Some([spot[0] + anchor[0] - centre[0], spot[1] + anchor[1] - centre[1]]))
}

/// Duplicate all selected objects in one atomic batch, either as linked instances (`copy == false`)
/// or independent full script copies (`copy == true`).
///
/// - Whole-instance selections (all visible objects of a non-multi-solid-sketch instance, including
///   single-object primitives, merged solids, and full assemblies) emit `Change::Clone` / `Change::Copy`.
/// - Partial selections (e.g. one extruded solid from a multi-solid sketch, or one body of an
///   assembly) emit `Change::ClonePlaced` / `Change::CopyPlaced` for each selected object so
///   unselected siblings are not duplicated.
/// - In Design mode (`modeling == true`), steps along +X to a clear spot without failing with
///   print-bed `no_room` errors; in Print mode, honors printable nozzle reach and `free_spot`.
pub fn duplicate_parts(
    c: &Compiled,
    ev: &Evaluated,
    objects: &[String],
    copy: bool,
    modeling: bool,
) -> Result<Vec<Change>, String> {
    let round = |v: f64| {
        let r = (v * 1000.0).round() / 1000.0;
        if r.abs() < 1e-9 { 0.0 } else { r }
    };
    let mut unique: Vec<String> = Vec::new();
    for obj in objects {
        if !unique.contains(obj) {
            unique.push(obj.clone());
        }
    }
    // Group selected placed objects by instance name in selection order.
    let mut group_order: Vec<String> = Vec::new();
    let mut groups: std::collections::HashMap<String, Vec<(String, usize)>> = std::collections::HashMap::new();
    for obj in &unique {
        let Some((inst, emitted)) = c.object(obj) else { continue };
        let Some(idx) = ev.plate.placed_parts().position(|p| p.object == *obj) else { continue };
        let entry = groups.entry(inst.name.clone()).or_insert_with(|| {
            group_order.push(inst.name.clone());
            Vec::new()
        });
        entry.push((emitted.name.clone(), idx));
    }
    if group_order.is_empty() {
        return Ok(Vec::new());
    }

    enum PlanItem {
        WholeInstance { instance: String, anchor: [f64; 2] },
        SinglePlaced { instance: String, object: String, idx: usize },
    }

    let mut plan: Vec<PlanItem> = Vec::new();
    let mut all_indices: Vec<usize> = Vec::new();
    for inst_name in &group_order {
        let Some(inst) = c.instance(inst_name) else { continue };
        let sel = &groups[inst_name];
        let placed_of_inst: Vec<usize> = ev
            .plate
            .placed_parts()
            .enumerate()
            .filter(|(_, p)| split_id(&p.object).is_some_and(|(i, _)| i == inst.name))
            .map(|(i, _)| i)
            .collect();
        let all_selected = !placed_of_inst.is_empty()
            && placed_of_inst.iter().all(|idx| sel.iter().any(|(_, s)| s == idx));
        let multi_solid_sketch = sketch_of(c, &inst.name).is_some() && inst.script.objects.len() > 1;
        if all_selected && !multi_solid_sketch {
            let anchor = inst
                .placed
                .first()
                .and_then(|placed| {
                    let id = fab_model::program::part_id(&inst.name, &inst.script.program.solids[placed.solid].id);
                    let i = ev.plate.placed_parts().position(|p| p.object == id)?;
                    origin(ev, i).map(|o| [o[0], o[1]])
                })
                .or_else(|| sel.first().and_then(|(_, idx)| origin(ev, *idx).map(|o| [o[0], o[1]])));
            let Some(anchor) = anchor else { continue };
            plan.push(PlanItem::WholeInstance { instance: inst.name.clone(), anchor });
            all_indices.extend(placed_of_inst);
        } else {
            for (emitted, idx) in sel {
                plan.push(PlanItem::SinglePlaced {
                    instance: inst.name.clone(),
                    object: emitted.clone(),
                    idx: *idx,
                });
                all_indices.push(*idx);
            }
        }
    }
    if plan.is_empty() || all_indices.is_empty() {
        return Ok(Vec::new());
    }

    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    let mut any_bounds = false;
    for &idx in &all_indices {
        if let Some(part) = ev.plate.placed_part(idx) {
            let b = part.bounds();
            for k in 0..3 {
                lo[k] = lo[k].min(b.min[k]);
                hi[k] = hi[k].max(b.max[k]);
            }
            any_bounds = true;
        }
    }
    if !any_bounds {
        return Ok(Vec::new());
    }
    let size = [(hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0)];
    let height = (hi[2] - lo[2]).max(0.0);
    let centre = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let stride_x = (size[0] + 10.0).max(20.0);
    let is_clear = |spot: [f64; 2]| {
        ev.plate.placed_parts().all(|p| {
            let b = p.bounds();
            spot[0] + size[0] * 0.5 + 10.0 <= b.min[0]
                || spot[0] - size[0] * 0.5 - 10.0 >= b.max[0]
                || spot[1] + size[1] * 0.5 + 10.0 <= b.min[1]
                || spot[1] - size[1] * 0.5 - 10.0 >= b.max[1]
        })
    };
    let spot = if modeling {
        (1..=32)
            .map(|step| [centre[0] + stride_x * step as f64, centre[1]])
            .find(|cand| is_clear(*cand))
            .unwrap_or([centre[0] + stride_x, centre[1]])
    } else {
        let beside = [hi[0] + 10.0 + size[0] * 0.5, centre[1]];
        let colours: Vec<&str> = all_indices.iter().flat_map(|&i| ev.part_colours(i)).collect();
        let nozzles = ev.nozzles_for(&colours);
        match (is_clear(beside) && spot_reached(ev, beside, size, height, &nozzles))
            .then_some(beside)
            .or_else(|| free_spot(ev, size, height, &nozzles))
        {
            Some(spot) => spot,
            None => return Err(no_room(&ev.machine, &group_order[0], size, &nozzles)),
        }
    };
    let delta = [spot[0] - centre[0], spot[1] - centre[1]];

    let mut out = Vec::with_capacity(plan.len());
    for item in plan {
        match item {
            PlanItem::WholeInstance { instance, anchor } => {
                let at = [round(anchor[0] + delta[0]), round(anchor[1] + delta[1])];
                out.push(if copy {
                    Change::Copy { instance, at: Some(at) }
                } else {
                    Change::Clone { instance, at: Some(at) }
                });
            }
            PlanItem::SinglePlaced { instance, object, idx } => {
                let Some(orig) = origin(ev, idx) else { continue };
                let h = ev.placed_handles(idx).cloned().unwrap_or_default();
                let at = [round(orig[0] + delta[0]), round(orig[1] + delta[1])];
                let z = round(orig[2]);
                out.push(if copy {
                    Change::CopyPlaced { instance, object, at, z, rotate: h.rotate, drop: h.drop }
                } else {
                    Change::ClonePlaced { instance, object, at, z, rotate: h.rotate, drop: h.drop }
                });
            }
        }
    }
    Ok(out)
}

/// A free spot for a new object of footprint `size` (mm) named `name`, in the colour a new
/// object prints in: where its nozzle reaches, or why there is none. Its height is not known
/// before it builds: the spot keeps its skirt in reach, and an outer brim the job gives every
/// part, not an automatic brim a tall narrow one would get.
fn new_object_at(ev: &Evaluated, name: &str, size: [f64; 2]) -> Result<[f64; 2], String> {
    let nozzles = ev.nozzles_for(&[ev.new_object_colour()]);
    free_spot(ev, size, 0.0, &nozzles).ok_or_else(|| no_room(&ev.machine, name, size, &nozzles))
}

/// Resolve the whole selection before changing anything. A body's emitted object is the
/// unit of deletion; deduplicate assemblies, then remove links before their base can promote
/// one. Count placed objects, not everything the script emits (some were already deleted).
pub fn delete_edits(c: &Compiled, objects: &[String], scripts: bool) -> Result<Vec<Change>, String> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut targets = BTreeMap::<String, BTreeSet<String>>::new();
    for id in objects {
        let Some((instance, object)) = c.object(id) else {
            return Err("The selected part is no longer in the current model. Select it again to delete it.".into());
        };
        targets.entry(if scripts { instance.script_instance.clone() } else { instance.name.clone() })
            .or_default().insert(object.name.clone());
    }
    if scripts {
        return Ok(targets.into_keys().map(|instance| Change::RemoveScript { instance }).collect());
    }
    let mut targets: Vec<_> = targets.into_iter().collect();
    targets.sort_by_key(|(instance, _)| std::cmp::Reverse(split_link(instance).1));
    let mut out = Vec::new();
    for (instance, objects) in targets {
        let inst = c.instance(&instance).expect("resolved instance");
        // Deleting an extruded/lofted/walled 3D solid from a sketch removes only the 3D solid(s)
        // while keeping the source 2D shapes/splines intact (unless the sketch has no shapes left,
        // or the user deleted a linked clone / chose "Delete script").
        if split_link(&instance).1 == 0 {
            if let Some((file, sketch, renew)) = sketch_of(c, &instance) {
                let shared_file = c.instances.iter().filter(|i| i.script.file == file).count() > 1;
                if !shared_file {
                    let gone: Vec<String> = objects.iter().cloned().collect();
                    let next = sketch.without_solids(&gone);
                    if next.solids.len() < sketch.solids.len() {
                        if next.splines.is_empty() && next.solids.is_empty() {
                            out.push(Change::RemoveInstance { instance });
                        } else {
                            out.extend(fab_model::sketch::changes_preserving_paint(
                                &c.strokes,
                                &instance,
                                &file,
                                false,
                                renew,
                                Some(&sketch),
                                &next,
                            ));
                            // Clear any per-instance param overrides belonging to removed solids
                            // so recompiling the rewritten sketch script never rejects stale params.
                            for (param_name, _) in &inst.params {
                                if gone.iter().any(|solid| {
                                    param_name == solid
                                        || param_name
                                            .strip_prefix(solid.as_str())
                                            .is_some_and(|rest| rest.starts_with('_'))
                                }) {
                                    out.push(Change::Param {
                                        instance: instance.clone(),
                                        name: param_name.clone(),
                                        value: None,
                                    });
                                }
                            }
                        }
                        continue;
                    }
                }
            }
        }
        if inst.placed.iter().all(|p| objects.contains(&p.object)) {
            out.push(Change::RemoveInstance { instance });
        } else {
            // Unspecified objects are placed automatically. Keep an explicit omission until
            // the last object is removed; compile_state omits it from both plate and list.
            out.extend(objects.into_iter().map(|object| Change::Place { instance: instance.clone(), object, arg: PlaceArg::Show(false) }));
        }
    }
    Ok(out)
}

/// One placement change per placement the objects name (assembly rows can name several bodies
/// of the same placement).
fn placements(c: &Compiled, objects: &[String], arg: PlaceArg) -> Vec<Change> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for object in objects {
        if let Some(Change::Place { instance, object, arg }) = Change::place(c, object, arg.clone()) {
            if seen.insert((instance.clone(), object.clone())) { out.push(Change::Place { instance, object, arg }); }
        }
    }
    out
}

/// The changes of one direct edit (empty when there is nothing to do), or why it cannot be
/// made (no free spot for a new object).
pub fn edits(c: &Compiled, ev: &Evaluated, action: &PartAction) -> Result<Vec<Change>, String> {
    if let Some(out) = sketch_edits(c, ev, action) {
        return out;
    }
    let place = |object: &str, arg: PlaceArg| Change::place(c, object, arg).into_iter().collect::<Vec<_>>();
    Ok(match action {
        PartAction::Place { object, at, z: Some(z), rotate } => {
            let Some(i) = ev.plate.placed_parts().position(|p| p.object == *object) else { return Ok(Vec::new()) };
            let h = ev.placed_handles(i).cloned().unwrap_or_default();
            let round = |v: f64| (v * 1000.0).round() / 1000.0;
            let dturn = rotate - h.rotate[2];
            let rot = if dturn.abs() < 1e-6 {
                h.rotate
            } else {
                let (s, co) = dturn.to_radians().sin_cos();
                let rz = [[co, -s, 0.0], [s, co, 0.0], [0.0, 0.0, 1.0]];
                let r0 = fab_model::eval::rotation_xyz(h.rotate);
                let mul: [[f64; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|k| (0..3).map(|m| rz[r][m] * r0[m][k]).sum()));
                let e = fab_model::eval::euler_xyz(&mul);
                if e[0].abs() < 1e-3 && e[1].abs() < 1e-3 { [0.0, 0.0, round(e[2])] } else { e.map(round) }
            };
            let mut out = place(object, PlaceArg::At(Some([round(at[0]), round(at[1])])));
            out.extend(place(object, PlaceArg::Z(round(*z))));
            out.extend(place(object, PlaceArg::Rotate(rot)));
            out.extend(place(object, PlaceArg::Drop(false)));
            out
        }
        PartAction::Tilt { object, axis, deg, pivot } => {
            let Some(i) = ev.plate.placed_parts().position(|p| p.object == *object) else { return Ok(Vec::new()) };
            let (Some(o), Some(part)) = (origin(ev, i), ev.plate.placed_part(i)) else { return Ok(Vec::new()) };
            let c = pivot.unwrap_or_else(|| part.bounds().center());
            let (s, co) = deg.to_radians().sin_cos();
            let r = if *axis == 0 { [[1.0, 0.0, 0.0], [0.0, co, -s], [0.0, s, co]] } else { [[co, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, co]] };
            let new_o: [f64; 3] = std::array::from_fn(|row| c[row] + r[row][0] * (o[0] - c[0]) + r[row][1] * (o[1] - c[1]) + r[row][2] * (o[2] - c[2]));
            let h = ev.placed_handles(i).cloned().unwrap_or_default();
            let r0 = fab_model::eval::rotation_xyz(h.rotate);
            let mul: [[f64; 3]; 3] = std::array::from_fn(|row| std::array::from_fn(|k| (0..3).map(|m| r[row][m] * r0[m][k]).sum()));
            let e = fab_model::eval::euler_xyz(&mul);
            let round = |v: f64| (v * 1000.0).round() / 1000.0;
            let rot = if e[0].abs() < 1e-3 && e[1].abs() < 1e-3 { [0.0, 0.0, round(e[2])] } else { e.map(round) };
            let mut out = place(object, PlaceArg::At(Some([round(new_o[0]), round(new_o[1])])));
            out.extend(place(object, PlaceArg::Z(round(new_o[2]))));
            out.extend(place(object, PlaceArg::Rotate(rot)));
            out.extend(place(object, PlaceArg::Drop(false)));
            out
        }
        PartAction::Drop { object } => {
            // A sketch solid's geometry lives in its splines (or composed region's Z): dropping it
            // shifts them so the solid rests on Z = 0 and its sketch handles stay aligned.
            if let Some((inst, emitted)) = c.object(object) {
                if let Some((file, mut sketch, renew)) = sketch_of(c, &inst.name) {
                    if let Some(idx) = sketch.solids.iter().position(|s| s.name == emitted.name) {
                        let old = sketch.clone();
                        let min_z = ev.plate.placed_parts().find(|p| p.object == *object).map(|p| p.bounds().min[2]).unwrap_or(0.0);
                        let round = |v: f64| (v * 1000.0).round() / 1000.0;
                        if let fab_model::sketch::Make::ExtrudeRegion { z, .. } = &mut sketch.solids[idx].make {
                            *z = round(*z - min_z);
                        } else {
                            let names: Vec<String> = sketch.solids[idx].make.splines().into_iter().map(str::to_string).collect();
                            for s in &mut sketch.splines {
                                if names.iter().any(|n| n == &s.name) {
                                    if let Some(pl) = &mut s.plane {
                                        pl.origin[2] = round(pl.origin[2] - min_z);
                                    } else {
                                        s.z = round(s.z - min_z);
                                    }
                                }
                            }
                        }
                        return Ok(fab_model::sketch::changes_preserving_paint(&c.strokes, &inst.name, &file, false, renew, Some(&old), &sketch));
                    }
                }
            }
            place(object, PlaceArg::Drop(true))
        }
        PartAction::SetPrint { objects, print } => placements(c, objects, PlaceArg::Print(*print)),
        PartAction::SetHidden { objects, hidden } => placements(c, objects, PlaceArg::Hidden(*hidden)),
        PartAction::Rename { object, name } => place(object, PlaceArg::Name(Some(name.clone()))),
        // The insert's own statement in its script: `embed: true`, or none (it rides in its part).
        // Each script once, though linked placements share it.
        PartAction::SetEmbed { objects, embed } => {
            let mut out = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for object in objects {
                // a heat-set insert melts in after the print: it is never printed into its part
                let Some((inst, emitted)) = c.object(object).filter(|(_, e)| e.insert.as_ref().is_some_and(|i| i.melt.is_none())) else { continue };
                let solid = inst.script.program.solids[emitted.solid].id.clone();
                if seen.insert((inst.script.file.clone(), solid.clone())) {
                    let edit = fab_model::Edit::RootArg { kind: "insert".into(), solid, name: "embed".into(), code: embed.then(|| "true".to_string()) };
                    out.push(Change::Script { file: inst.script.file.clone(), edit });
                }
            }
            out
        }
        // Its `place` scale itself, along its own axes, about its origin, which stays: a part the
        // plate arranges is set down where it stands, or its new size would move it.
        PartAction::Scale { object, scale } => {
            let mut out = place(object, PlaceArg::Scale(scale.map(|k| ((k * 1000.0).round() / 1000.0).clamp(0.001, 1000.0))));
            if let Some(o) = ev.plate.placed_parts().position(|p| p.object == *object).and_then(|i| origin(ev, i)) {
                out.extend(place(object, PlaceArg::At(Some([o[0], o[1]]))));
            }
            out
        }
        PartAction::SetColor { objects, color } => {
            // An implicit colour (a part that named none) becomes the project's.
            let mut out: Vec<Change> = (!c.colors.iter().any(|x| x.name == *color)).then(|| Change::Color { name: color.clone(), set: Some(color_def(ev, color)) }).into_iter().collect();
            out.extend(placements(c, objects, PlaceArg::Color(Some(color.clone()))));
            out
        }
        PartAction::MapColor { color, printer, at } => {
            let def = match at {
                Some((side, tray)) => saved_at(color_def(ev, color), printer, side, tray),
                None => {
                    let mut def = color_def(ev, color);
                    def.at.retain(|a| a.printer != *printer);
                    def
                }
            };
            vec![Change::Color { name: color.clone(), set: Some(def) }]
        }
        PartAction::SetColorRgb { color, rgb } => {
            let mut def = color_def(ev, color);
            def.rgb = rgb.map(fab_model::program::color_srgb);
            vec![Change::Color { name: color.clone(), set: Some(def) }]
        }
        PartAction::AssignTray { objects, color, printer, side, tray, paint } if paint.is_empty() => {
            let (name, change) = tray_color(ev, color, printer, side, tray);
            let mut out = vec![change];
            out.extend(placements(c, objects, PlaceArg::Color(Some(name))));
            out
        }
        PartAction::SetPrintSetting { objects, key, value } => objects.iter().flat_map(|object| place(object, PlaceArg::Setting { key: key.clone(), value: value.clone() })).collect(),
        PartAction::ApplyPrintSettings { objects, settings } => {
            let clean: Vec<(String, String)> = settings
                .iter()
                .filter(|(k, _)| fab_plate::print_setting(k).is_some_and(|s| !matches!(s.scope, fab_plate::SettingScope::Plate(_))))
                .filter_map(|(k, v)| fab_plate::checked_value(k, v).ok().map(|checked| (k.clone(), checked)))
                .collect();
            objects.iter().flat_map(|object| place(object, PlaceArg::Settings(clean.clone()))).collect()
        }
        PartAction::DeleteTree { object, tips } => place(object, PlaceArg::NoTree(tips.clone())),
        PartAction::ClearPrintSettings { objects } => objects.iter().flat_map(|object| place(object, PlaceArg::Settings(Vec::new()))).collect(),
        PartAction::CopyPrintSettings { from, to } => {
            let Some(part) = ev.plate.placed_parts().find(|p| p.object == *from) else { return Ok(Vec::new()) };
            let own: Vec<(String, String)> = fab_plate::own_settings(&part.print).cloned().collect();
            to.iter().flat_map(|object| place(object, PlaceArg::Settings(own.clone()))).collect()
        }
        PartAction::SetPlateSetting { key, value } => match value {
            Some(value) => vec![Change::PlateSettings { set: vec![(key.clone(), value.clone())], reset: Vec::new() }],
            None => vec![Change::PlateSettings { set: Vec::new(), reset: vec![key.clone()] }],
        },
        PartAction::ApplyPlateSettings { settings } => {
            let set: Vec<(String, String)> = settings
                .iter()
                .filter(|(k, _)| fab_plate::print_setting(k).is_some())
                .filter_map(|(k, v)| fab_plate::checked_value(k, v).ok().map(|checked| (k.clone(), checked)))
                .collect();
            let reset: Vec<String> = ev
                .plate
                .settings
                .iter()
                .map(|(k, _)| k.clone())
                .filter(|k| !set.iter().any(|(sk, _)| sk == k))
                .collect();
            vec![Change::PlateSettings { set, reset }]
        }
        PartAction::ClearPlateSettings => vec![Change::PlateSettings { set: Vec::new(), reset: ev.plate.settings.iter().map(|(k, _)| k.clone()).collect() }],
        PartAction::SetArrangeGap(gap) => vec![Change::ArrangeGap(Some(*gap))],
        // Every object back to its slot in the plate's arrangement, seated on the bed.
        PartAction::Arrange => {
            let mut out = Vec::new();
            for i in &c.instances {
                for o in &i.script.objects {
                    out.push(Change::Place { instance: i.name.clone(), object: o.name.clone(), arg: PlaceArg::At(None) });
                    out.push(Change::Place { instance: i.name.clone(), object: o.name.clone(), arg: PlaceArg::Drop(true) });
                }
            }
            out
        }
        // Pin every currently auto-arranged (`at: None`) object at its current bed origin so
        // auto-arrange turns off without moving any part.
        PartAction::PinArranged => {
            let round = |v: f64| {
                let r = (v * 1000.0).round() / 1000.0;
                if r.abs() < 1e-9 { 0.0 } else { r }
            };
            let mut seen = std::collections::HashSet::new();
            let mut out = Vec::new();
            for i in &c.instances {
                for placed in &i.placed {
                    if !placed.show || placed.at.is_some() {
                        continue;
                    }
                    if !seen.insert((i.name.as_str(), placed.object.as_str())) {
                        continue;
                    }
                    let id = fab_model::program::part_id(&i.name, &i.script.program.solids[placed.solid].id);
                    let at = ev
                        .plate
                        .placed_parts()
                        .position(|p| p.object == id)
                        .and_then(|idx| origin(ev, idx))
                        .map(|o| [round(o[0]), round(o[1])])
                        .unwrap_or([0.0, 0.0]);
                    out.push(Change::Place {
                        instance: i.name.clone(),
                        object: placed.object.clone(),
                        arg: PlaceArg::At(Some(at)),
                    });
                }
            }
            out
        }
        // One linked placement or an independent script, with its source overrides.
        PartAction::DuplicateLinked { object } | PartAction::DuplicateCopy { object } => {
            let Some((inst, _)) = c.object(object) else { return Ok(Vec::new()) };
            let Some(at) = duplicate_at(c, ev, object)? else { return Ok(Vec::new()) };
            vec![if matches!(action, PartAction::DuplicateCopy { .. }) {
                Change::Copy { instance: inst.name.clone(), at: Some(at) }
            } else {
                Change::Clone { instance: inst.name.clone(), at: Some(at) }
            }]
        }
        PartAction::DuplicateParts { objects, copy } => {
            return duplicate_parts(c, ev, objects, *copy, false);
        }
        // A demo object's script (once in the project, however it was edited), placed in a free spot.
        PartAction::Add { shape } if crate::demo_part::ADDABLE.iter().any(|(id, ..)| id == shape) => {
            let (_, file, source, size) = crate::demo_part::ADDABLE.iter().find(|(id, ..)| id == shape).unwrap();
            let source = (!c.instances.iter().any(|i| i.script.file == *file)).then(|| source.to_string());
            vec![Change::AddInstance { file: file.to_string(), source, name: None, at: Some(new_object_at(ev, shape, *size)?) }]
        }
        // A new object script of one primitive, placed in a free spot.
        PartAction::Add { shape } => {
            let name = next_primitive_name(c, shape);
            let code = fab_model::program::add_preset(shape);
            let source = format!("{}let {name} = {code}\nobject({name})\n", fab_model::program::EMPTY);
            let at = new_object_at(ev, &name, [30.0, 30.0])?;
            vec![Change::AddInstance { file: script_file(&name), source: Some(source), name: Some(name), at: Some(at) }]
        }
        // A new 3D primitive placed interactively at the user's clicked or dragged location.
        PartAction::AddPrimitive { kind, at, z, size, plane } => {
            if !at.iter().all(|v| v.is_finite()) || !z.is_finite() {
                return Err("Primitive placement coordinates must be finite.".into());
            }
            let name = next_primitive_name(c, kind.shape_id());
            let (source, origin_z_offset, scale) = primitive_source(&name, *kind, *size);
            if let Some(pl) = plane {
                let origin_3d = pl.to_plate(*at, *z + origin_z_offset);
                let r = [
                    [pl.u[0], pl.v[0], pl.normal[0]],
                    [pl.u[1], pl.v[1], pl.normal[1]],
                    [pl.u[2], pl.v[2], pl.normal[2]],
                ];
                let rotate = fab_model::eval::euler_xyz(&r);
                let mut out = vec![Change::AddInstance {
                    file: script_file(&name),
                    source: Some(source),
                    name: Some(name.clone()),
                    at: Some([origin_3d[0], origin_3d[1]]),
                }];
                out.push(Change::Place {
                    instance: name.clone(),
                    object: name.clone(),
                    arg: PlaceArg::Drop(false),
                });
                if let Some(sc) = scale {
                    out.push(Change::Place {
                        instance: name.clone(),
                        object: name.clone(),
                        arg: PlaceArg::Scale(sc),
                    });
                }
                if rotate.iter().any(|deg| deg.abs() > 1e-4) {
                    out.push(Change::Place {
                        instance: name.clone(),
                        object: name.clone(),
                        arg: PlaceArg::Rotate(rotate),
                    });
                }
                out.push(Change::Place {
                    instance: name.clone(),
                    object: name,
                    arg: PlaceArg::Z(origin_3d[2]),
                });
                out
            } else {
                let mut out = vec![Change::AddInstance {
                    file: script_file(&name),
                    source: Some(source),
                    name: Some(name.clone()),
                    at: Some(*at),
                }];
                if let Some(sc) = scale {
                    out.push(Change::Place {
                        instance: name.clone(),
                        object: name.clone(),
                        arg: PlaceArg::Scale(sc),
                    });
                }
                if z.abs() > 1e-3 {
                    out.push(Change::Place {
                        instance: name.clone(),
                        object: name.clone(),
                        arg: PlaceArg::Drop(false),
                    });
                    out.push(Change::Place {
                        instance: name.clone(),
                        object: name,
                        arg: PlaceArg::Z(z + origin_z_offset),
                    });
                }
                out
            }
        }
        PartAction::SeamBevel { instance, value, chamfer } => {
            return crate::merge::seam_bevel_edits(c, instance, *value, *chamfer);
        }
        PartAction::MakeReal { objects } => {
            // Collect unique script instances, processing `link > 0` before `link == 0` so making
            // an entire linked group real leaves the original `link == 0` script in place without
            // an extra fork.
            let mut entries: Vec<(u32, String)> = Vec::new();
            for obj in objects {
                let Some((inst, _)) = c.object(obj) else { continue };
                if !entries.iter().any(|(_, n)| n == &inst.name) {
                    entries.push((inst.link, inst.name.clone()));
                }
            }
            entries.sort_by(|a, b| (a.0 == 0).cmp(&(b.0 == 0)).then(a.0.cmp(&b.0)));
            entries.into_iter().map(|(_, instance)| Change::MakeReal { instance }).collect()
        }
        PartAction::ObjectArray { objects, pivot, copies, full_copy } => {
            let mut unique: Vec<String> = Vec::new();
            for obj in objects {
                if !unique.contains(obj) {
                    unique.push(obj.clone());
                }
            }
            if unique.is_empty() || copies.is_empty() {
                return Ok(Vec::new());
            }
            let round = |v: f64| {
                let r = (v * 1000.0).round() / 1000.0;
                if r.abs() < 1e-9 { 0.0 } else { r }
            };
            let mut out = Vec::with_capacity(unique.len() * copies.len());
            for (delta_mm, rot_deg) in copies {
                let r_arr = fab_model::eval::rotation_xyz(*rot_deg);
                for obj in &unique {
                    let Some((inst, emitted)) = c.object(obj) else {
                        return Err(format!("Selected object '{obj}' is no longer in the model."));
                    };
                    let Some(idx) = ev.plate.placed_parts().position(|p| p.object == *obj) else {
                        return Err(format!("Selected object '{obj}' is not placed on the plate."));
                    };
                    let Some(orig) = origin(ev, idx) else {
                        return Err(format!("Selected object '{obj}' has no transform frame."));
                    };
                    let h = ev.placed_handles(idx).cloned().unwrap_or_default();
                    let rel = [orig[0] - pivot[0], orig[1] - pivot[1], orig[2] - pivot[2]];
                    let new_orig: [f64; 3] = std::array::from_fn(|row| {
                        round(
                            pivot[row]
                                + r_arr[row][0] * rel[0]
                                + r_arr[row][1] * rel[1]
                                + r_arr[row][2] * rel[2]
                                + delta_mm[row],
                        )
                    });
                    let r0 = fab_model::eval::rotation_xyz(h.rotate);
                    let mul: [[f64; 3]; 3] = std::array::from_fn(|row| {
                        std::array::from_fn(|col| (0..3).map(|m| r_arr[row][m] * r0[m][col]).sum())
                    });
                    let e = fab_model::eval::euler_xyz(&mul);
                    let rot = if e[0].abs() < 1e-3 && e[1].abs() < 1e-3 {
                        [0.0, 0.0, round(e[2])]
                    } else {
                        e.map(round)
                    };
                    let drop = h.drop
                        && delta_mm[2].abs() < 1e-4
                        && rot_deg[0].abs() < 1e-4
                        && rot_deg[1].abs() < 1e-4;
                    out.push(if *full_copy {
                        Change::CopyPlaced {
                            instance: inst.name.clone(),
                            object: emitted.name.clone(),
                            at: [new_orig[0], new_orig[1]],
                            z: new_orig[2],
                            rotate: rot,
                            drop,
                        }
                    } else {
                        Change::ClonePlaced {
                            instance: inst.name.clone(),
                            object: emitted.name.clone(),
                            at: [new_orig[0], new_orig[1]],
                            z: new_orig[2],
                            rotate: rot,
                            drop,
                        }
                    });
                }
            }
            out
        }
        _ => Vec::new(),
    })
}

/// Sketch `instance`'s script file and what it holds, if it is a sketch, and whether it is one
/// written while splines were parts (rewritten whole: `sketch::changes`' `renew`).
pub(crate) fn sketch_of(c: &Compiled, instance: &str) -> Option<(String, fab_model::sketch::Sketch, bool)> {
    let inst = c.instances.iter().find(|i| i.name == instance)?;
    let source = inst.script.source();
    Some((inst.script.file.clone(), fab_model::sketch::Sketch::parse(source)?, fab_model::sketch::has_rods(source)))
}

fn to_model_plane(pl: fab::api::SketchPlane) -> fab_model::sketch::SketchPlane {
    fab_model::sketch::SketchPlane { origin: pl.origin, u: pl.u, v: pl.v, normal: pl.normal }
}

fn from_model_plane(pl: fab_model::sketch::SketchPlane) -> fab::api::SketchPlane {
    fab::api::SketchPlane { origin: pl.origin, u: pl.u, v: pl.v, normal: pl.normal }
}

fn to_model_project(pr: &fab::api::SketchProject) -> fab_model::sketch::SketchProject {
    fab_model::sketch::SketchProject { target: pr.target.clone(), dir: pr.dir }
}

fn from_model_project(pr: fab_model::sketch::SketchProject) -> fab::api::SketchProject {
    fab::api::SketchProject { target: pr.target, dir: pr.dir }
}

/// Sketch `instance`'s script file and its text with `splines` set as given (a drag's live
/// preview), if it is a sketch the tool can write.
pub fn sketch_preview(c: &Compiled, live: &fab::api::SketchLive) -> Option<(String, String)> {
    let (file, mut sketch, renew) = sketch_of(c, &live.instance)?;
    if renew {
        return None;
    }
    let old = sketch.clone();
    for set in &live.splines {
        let s = sketch.splines.iter_mut().find(|s| s.name == set.name)?;
        (s.points, s.z, s.smooth, s.closed, s.handles, s.shape, s.plane, s.project) = (
            set.points.clone(),
            set.z,
            set.smooth,
            set.closed,
            set.handles.clone(),
            set.shape.map(|s| s.to_text()).or_else(|| set.text.as_ref().map(|t| t.to_text())),
            set.plane.map(to_model_plane),
            set.project.as_ref().map(to_model_project),
        );
    }
    if let Some((name, make)) = &live.remake {
        sketch.solids.iter_mut().find(|s| s.name == *name)?.make = to_make(make);
    }
    let edited_names: Vec<&str> = live.splines.iter().map(|s| s.name.as_str()).collect();
    if sketch.promote_edited_wall_rims(&old, &edited_names).is_err() {
        return None;
    }
    let warp = fab_model::sketch::SketchWarp::between(&old, &sketch);
    if warp.is_active() {
        warp.remap_tail(&mut sketch.tail);
    }
    Some((file, sketch.source()))
}

/// Refresh sampled 3D surface paths on any `Make::Sweep` whose rail spline is projected onto a 3D
/// object (`sp.project == Some(...)`), and clear stale cached paths when unprojected.
fn resolve_sweep_projected_paths(ev: &Evaluated, sketch: &mut fab_model::sketch::Sketch) -> Result<(), String> {
    let paths: Vec<(usize, Result<Vec<[f64; 3]>, String>)> = sketch
        .solids
        .iter()
        .enumerate()
        .filter_map(|(i, solid)| {
            let fab_model::sketch::Make::Sweep { path, .. } = &solid.make else { return None };
            let sp = sketch.spline(path)?;
            if sp.project.is_some() {
                Some((i, crate::project::sample_projected_path_3d(ev, sp)))
            } else {
                Some((i, Ok(Vec::new())))
            }
        })
        .collect();
    for (i, res) in paths {
        let pts = res?;
        if let fab_model::sketch::Make::Sweep { path_3d, .. } = &mut sketch.solids[i].make {
            *path_3d = pts;
        }
    }
    Ok(())
}

/// The edits of the sketch tool's actions (a spline added, splines set or taken out, a solid made
/// of them), each one batch; None for any other action. Preserves all paint/support statements in
/// the sketch script and atomically warps brush strokes & flood seeds when solid geometry changes.
fn sketch_edits(c: &Compiled, ev: &Evaluated, action: &PartAction) -> Option<Result<Vec<Change>, String>> {
    use fab_model::sketch::{changes_preserving_paint, Sketch, Spline};
    let gone = || Err::<Vec<Change>, String>("That sketch is no longer in the plate.".into());
    Some(match action {
        PartAction::SketchAdd { instance, section } => {
            let (file, mut sketch, new, renew) = match sketch_of(c, instance) {
                Some((file, sketch, renew)) => (file, sketch, false, renew),
                None if c.instance(instance).is_none() => (script_file(instance), Sketch::default(), true, false),
                None => return Some(Err(format!("{instance} is not a sketch."))),
            };
            let name = sketch.free_name("spline");
            sketch.splines.push(Spline {
                name,
                points: section.points.clone(),
                z: section.z,
                smooth: section.smooth,
                closed: section.closed,
                handles: section.handles.clone(),
                shape: section.text.as_ref().map(|t| t.to_text()).or_else(|| section.shape.map(|s| s.to_text())),
                plane: section.plane.map(to_model_plane),
                project: None,
            });
            Ok(changes_preserving_paint(&c.strokes, instance, &file, new, renew, None, &sketch))
        }
        PartAction::SketchAddMany { instance, sections } => {
            let (file, mut sketch, new, renew) = match sketch_of(c, instance) {
                Some((file, sketch, renew)) => (file, sketch, false, renew),
                None if c.instance(instance).is_none() => (script_file(instance), Sketch::default(), true, false),
                None => return Some(Err(format!("{instance} is not a sketch."))),
            };
            let old = (!new).then(|| sketch.clone());
            for section in sections {
                let name = sketch.free_name("spline");
                sketch.splines.push(Spline {
                    name,
                    points: section.points.clone(),
                    z: section.z,
                    smooth: section.smooth,
                    closed: section.closed,
                    handles: section.handles.clone(),
                    shape: section.text.as_ref().map(|t| t.to_text()).or_else(|| section.shape.map(|s| s.to_text())),
                    plane: section.plane.map(to_model_plane),
                    project: None,
                });
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, new, renew, old.as_ref(), &sketch))
        }
        PartAction::SketchSet { instance, splines } | PartAction::SketchMove { instance, splines, .. } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            for set in splines {
                let Some(s) = sketch.splines.iter_mut().find(|s| s.name == set.name) else { return Some(gone()) };
                (s.points, s.z, s.smooth, s.closed, s.handles, s.shape, s.plane, s.project) = (
                    set.points.clone(),
                    set.z,
                    set.smooth,
                    set.closed,
                    set.handles.clone(),
                    set.text.as_ref().map(|t| t.to_text()).or_else(|| set.shape.map(|s| s.to_text())),
                    set.plane.map(to_model_plane),
                    set.project.as_ref().map(to_model_project),
                );
            }
            if let PartAction::SketchMove { remake: Some((name, make)), .. } = action {
                if let Some(s) = sketch.solids.iter_mut().find(|s| s.name == *name) {
                    s.make = to_make(make);
                }
            }
            let edited_names: Vec<&str> = splines.iter().map(|s| s.name.as_str()).collect();
            if let Err(why) = sketch.promote_edited_wall_rims(&old, &edited_names) {
                return Some(Err(why));
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchDelete { instance, splines } => {
            let Some((file, sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let next = sketch.without(splines);
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&sketch), &next))
        }
        PartAction::SketchBridge { primary, remove } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, &primary.instance) else { return Some(gone()) };
            let old = sketch.clone();
            let Some(s) = sketch.splines.iter_mut().find(|s| s.name == primary.name) else { return Some(gone()) };
            (s.points, s.z, s.smooth, s.closed, s.handles, s.shape, s.plane, s.project) = (
                primary.points.clone(),
                primary.z,
                primary.smooth,
                primary.closed,
                primary.handles.clone(),
                primary.text.as_ref().map(|t| t.to_text()).or_else(|| primary.shape.map(|sh| sh.to_text())),
                primary.plane.map(to_model_plane),
                primary.project.as_ref().map(to_model_project),
            );
            let mut separate_remove: Option<(&str, &str)> = None;
            if let Some((r_inst, r_name)) = remove.as_ref() {
                if r_inst == &primary.instance {
                    sketch = sketch.without(std::slice::from_ref(r_name));
                } else {
                    separate_remove = Some((r_inst.as_str(), r_name.as_str()));
                }
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            let mut edits = changes_preserving_paint(&c.strokes, &primary.instance, &file, false, renew, Some(&old), &sketch);
            if let Some((r_inst, r_name)) = separate_remove {
                if let Some((r_file, r_sketch, r_renew)) = sketch_of(c, r_inst) {
                    let r_next = r_sketch.without(&[r_name.to_string()]);
                    edits.extend(changes_preserving_paint(&c.strokes, r_inst, &r_file, false, r_renew, Some(&r_sketch), &r_next));
                }
            }
            Ok(edits)
        }
        PartAction::SketchProject { instance, splines, target, dir } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            if !len.is_finite() || len < 1e-9 {
                return Some(Err("Invalid projection direction.".into()));
            }
            let unit = [dir[0] / len, dir[1] / len, dir[2] / len];
            for name in splines {
                let Some(s) = sketch.splines.iter_mut().find(|s| s.name == *name) else { return Some(gone()) };
                s.project = Some(fab_model::sketch::SketchProject { target: target.clone(), dir: unit });
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchUnproject { instance, splines } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            for name in splines {
                let Some(s) = sketch.splines.iter_mut().find(|s| s.name == *name) else { return Some(gone()) };
                s.project = None;
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchMake { instance, make } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            if let Err(why) = push_sketch_make(&mut sketch, make) {
                return Some(Err(why));
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchMakeMany { instance, makes } => {
            if makes.is_empty() {
                return Some(Ok(Vec::new()));
            }
            let (file, mut sketch, new, renew) = match sketch_of(c, instance) {
                Some((file, sketch, renew)) => (file, sketch, false, renew),
                None if c.instance(instance).is_none() => (script_file(instance), Sketch::default(), true, false),
                None => return Some(Err(format!("{instance} is not a sketch."))),
            };
            let old = (!new).then(|| sketch.clone());
            for make in makes {
                if let Err(why) = push_sketch_make(&mut sketch, make) {
                    return Some(Err(why));
                }
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, new, renew, old.as_ref(), &sketch))
        }
        PartAction::SketchMakeBatch { batches } => {
            let mut grouped: Vec<(String, Vec<&fab::api::SketchMake>)> = Vec::new();
            for (instance, makes) in batches {
                if makes.is_empty() {
                    continue;
                }
                if let Some((_, list)) = grouped.iter_mut().find(|(i, _)| i == instance) {
                    list.extend(makes.iter());
                } else {
                    grouped.push((instance.clone(), makes.iter().collect()));
                }
            }
            if grouped.is_empty() {
                return Some(Ok(Vec::new()));
            }
            let mut out = Vec::new();
            for (instance, makes) in grouped {
                let (file, mut sketch, new, renew) = match sketch_of(c, &instance) {
                    Some((file, sketch, renew)) => (file, sketch, false, renew),
                    None if c.instance(&instance).is_none() => (script_file(&instance), Sketch::default(), true, false),
                    None => return Some(Err(format!("{instance} is not a sketch."))),
                };
                let old = (!new).then(|| sketch.clone());
                for make in makes {
                    if let Err(why) = push_sketch_make(&mut sketch, make) {
                        return Some(Err(why));
                    }
                }
                if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                    return Some(Err(why));
                }
                out.extend(changes_preserving_paint(&c.strokes, &instance, &file, new, renew, old.as_ref(), &sketch));
            }
            Ok(out)
        }
        PartAction::SketchRemake { instance, name, make } => {
            use fab_model::sketch::Make;
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            let make = to_make(make);
            if let Err(why) = sketch.check(&make) {
                return Some(Err(why));
            }
            let is_loft_extrude = |m: &Make| match m {
                Make::Extrude { taper, twist, .. } | Make::ExtrudeRegion { taper, twist, .. } => {
                    (taper[0] - 1.0).abs() > 1e-6 || (taper[1] - 1.0).abs() > 1e-6 || twist.abs() > 1e-6
                }
                Make::Loft { .. } => true,
                _ => false,
            };
            let prev_make = match sketch.solids.iter().find(|s| s.name == *name) {
                Some(s) => s.make.clone(),
                None => return Some(gone()),
            };
            let absorbed_cap = match &make {
                Make::Extrude { top, bottom, .. } | Make::ExtrudeRegion { top, bottom, .. } => {
                    sketch.sole_cap_bevel_post_op(name).is_some_and(|cap| {
                        !cap.has_custom_mode && ((cap.is_top && *top > 1e-4) || (!cap.is_top && *bottom > 1e-4))
                    })
                }
                _ => false,
            };
            if prev_make == make && !absorbed_cap {
                return Some(Ok(Vec::new()));
            }
            if absorbed_cap {
                sketch.drop_post_ops(name);
            } else if sketch.has_post_ops(name) {
                let was_loft = is_loft_extrude(&prev_make);
                let now_loft = is_loft_extrude(&make);
                if was_loft != now_loft {
                    sketch.sync_post_ops_cap_names(name, now_loft);
                }
            }
            if let Some(solid) = sketch.solids.iter_mut().find(|s| s.name == *name) {
                solid.make = make;
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut sketch) {
                return Some(Err(why));
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchExtrudeToLoft { instance, name } => {
            match extrude_to_loft_edits(c, instance, name) {
                Ok((edits, _)) => Ok(edits),
                Err(why) => Err(why),
            }
        }
        PartAction::SketchEdgeLoopCut { instance, name, axis, cuts } => {
            match edge_loop_cut_edits(c, instance, name, *axis, *cuts) {
                Ok((edits, _)) => Ok(edits),
                Err(why) => Err(why),
            }
        }
        PartAction::SketchLoft { splines } => {
            let mut unique: Vec<(String, String)> = Vec::new();
            for pair in splines {
                if !unique.contains(pair) {
                    unique.push(pair.clone());
                }
            }
            if unique.len() < 2 {
                return Some(Err("Loft: select two or more splines.".into()));
            }
            let primary_inst = unique[0].0.clone();
            let Some((p_file, mut p_sketch, p_renew)) = sketch_of(c, &primary_inst) else {
                return Some(gone());
            };
            let p_old = p_sketch.clone();
            let mut secondary: std::collections::BTreeMap<String, (String, Sketch, bool, Sketch, Vec<String>)> =
                std::collections::BTreeMap::new();
            let mut loft_names: Vec<String> = Vec::with_capacity(unique.len());
            for (inst, name) in &unique {
                if inst == &primary_inst {
                    if p_sketch.spline(name).is_none() {
                        return Some(gone());
                    }
                    loft_names.push(name.clone());
                } else {
                    if !secondary.contains_key(inst) {
                        let Some((s_file, s_sk, s_renew)) = sketch_of(c, inst) else {
                            return Some(gone());
                        };
                        secondary.insert(inst.clone(), (s_file, s_sk.clone(), s_renew, s_sk, Vec::new()));
                    }
                    let entry = secondary.get_mut(inst).unwrap();
                    let Some(sp) = entry.1.spline(name).cloned() else {
                        return Some(gone());
                    };
                    let dest_name = if p_sketch.spline(name).is_none()
                        && !p_sketch.solids.iter().any(|s| s.name == *name)
                    {
                        name.clone()
                    } else {
                        p_sketch.free_name("spline")
                    };
                    p_sketch.splines.push(Spline { name: dest_name.clone(), ..sp });
                    entry.4.push(name.clone());
                    loft_names.push(dest_name);
                }
            }
            let make = fab::api::SketchMake::Loft {
                of: loft_names,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: None,
            };
            if let Err(why) = push_sketch_make(&mut p_sketch, &make) {
                return Some(Err(why));
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut p_sketch) {
                return Some(Err(why));
            }
            let mut out = changes_preserving_paint(
                &c.strokes,
                &primary_inst,
                &p_file,
                false,
                p_renew,
                Some(&p_old),
                &p_sketch,
            );
            for (s_inst, (s_file, mut s_sketch, s_renew, s_old, imported)) in secondary {
                let used: std::collections::HashSet<String> = s_sketch
                    .solids
                    .iter()
                    .flat_map(|s| s.make.splines().into_iter().map(str::to_string))
                    .collect();
                s_sketch.splines.retain(|sp| !imported.contains(&sp.name) || used.contains(&sp.name));
                if s_sketch.splines.is_empty() && s_sketch.solids.is_empty() {
                    out.push(Change::RemoveInstance { instance: s_inst });
                } else if s_sketch.splines.len() != s_old.splines.len() {
                    out.extend(changes_preserving_paint(
                        &c.strokes,
                        &s_inst,
                        &s_file,
                        false,
                        s_renew,
                        Some(&s_old),
                        &s_sketch,
                    ));
                }
            }
            Ok(out)
        }
        PartAction::SketchSweep { profile, path } => {
            let (p_inst, p_name) = profile;
            let (w_inst, w_name) = path;
            let Some((p_file, mut p_sketch, p_renew)) = sketch_of(c, p_inst) else {
                return Some(gone());
            };
            if p_sketch.spline(p_name).is_none() {
                return Some(gone());
            }
            let p_old = p_sketch.clone();
            let mut secondary: Option<(String, String, Sketch, bool, Sketch)> = None;
            let path_name = if w_inst == p_inst {
                if p_sketch.spline(w_name).is_none() {
                    return Some(gone());
                }
                w_name.clone()
            } else {
                let Some((s_file, s_sk, s_renew)) = sketch_of(c, w_inst) else {
                    return Some(gone());
                };
                let Some(sp) = s_sk.spline(w_name).cloned() else {
                    return Some(gone());
                };
                let dest_name = if p_sketch.spline(w_name).is_none()
                    && !p_sketch.solids.iter().any(|s| s.name == *w_name)
                {
                    w_name.clone()
                } else {
                    p_sketch.free_name("spline")
                };
                p_sketch.splines.push(Spline { name: dest_name.clone(), ..sp });
                secondary = Some((w_inst.clone(), s_file, s_sk.clone(), s_renew, s_sk));
                dest_name
            };
            let make = fab::api::SketchMake::Sweep {
                profile: p_name.clone(),
                path: path_name,
            };
            if let Err(why) = push_sketch_make(&mut p_sketch, &make) {
                return Some(Err(why));
            }
            if let Err(why) = resolve_sweep_projected_paths(ev, &mut p_sketch) {
                return Some(Err(why));
            }
            let mut out = changes_preserving_paint(
                &c.strokes,
                p_inst,
                &p_file,
                false,
                p_renew,
                Some(&p_old),
                &p_sketch,
            );
            if let Some((s_inst, s_file, mut s_sketch, s_renew, s_old)) = secondary {
                let used: std::collections::HashSet<String> = s_sketch
                    .solids
                    .iter()
                    .flat_map(|s| s.make.splines().into_iter().map(str::to_string))
                    .collect();
                s_sketch.splines.retain(|sp| sp.name != *w_name || used.contains(&sp.name));
                if s_sketch.splines.is_empty() && s_sketch.solids.is_empty() {
                    out.push(Change::RemoveInstance { instance: s_inst });
                } else if s_sketch.splines.len() != s_old.splines.len() {
                    out.extend(changes_preserving_paint(
                        &c.strokes,
                        &s_inst,
                        &s_file,
                        false,
                        s_renew,
                        Some(&s_old),
                        &s_sketch,
                    ));
                }
            }
            Ok(out)
        }
        PartAction::SketchArray { instance, splines, pivot, copies } => {
            if splines.is_empty() || copies.is_empty() {
                return Some(Ok(Vec::new()));
            }
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            let round = |v: f64| {
                let r = (v * 1000.0).round() / 1000.0;
                if r.abs() < 1e-9 { 0.0 } else { r }
            };
            let sources: Vec<Spline> = splines
                .iter()
                .filter_map(|n| sketch.spline(n).cloned())
                .collect();
            if sources.is_empty() {
                return Some(gone());
            }
            for &(delta_uv, delta_z, rot_deg) in copies {
                let (sn, cs) = rot_deg.to_radians().sin_cos();
                let xform = |p: [f64; 2]| -> [f64; 2] {
                    let dx = p[0] - pivot[0];
                    let dy = p[1] - pivot[1];
                    [
                        round(pivot[0] + dx * cs - dy * sn + delta_uv[0]),
                        round(pivot[1] + dx * sn + dy * cs + delta_uv[1]),
                    ]
                };
                for src in &sources {
                    let name = sketch.free_name("spline");
                    let points: Vec<[f64; 2]> = src.points.iter().map(|&p| xform(p)).collect();
                    let shape = if let Some(mut sh) = src.shape.as_deref().and_then(fab::api::SketchShape::from_text) {
                        sh.center = xform(sh.center);
                        sh.turn = round(sh.turn + rot_deg);
                        Some(sh.to_text())
                    } else if let Some(mut tx) = src.shape.as_deref().and_then(fab::api::SketchText::from_text) {
                        tx.center = xform(tx.center);
                        tx.turn = round(tx.turn + rot_deg);
                        Some(tx.to_text())
                    } else {
                        None
                    };
                    sketch.splines.push(Spline {
                        name,
                        points,
                        z: round(src.z + delta_z),
                        smooth: src.smooth,
                        closed: src.closed,
                        handles: src.handles.clone(),
                        shape,
                        plane: src.plane,
                        project: None,
                    });
                }
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        _ => return None,
    })
}

/// Build the atomic model changes to convert an extrusion (`instance`/`name`) into a loft by
/// materializing its top end shape as a real editable spline while preserving bevel/chamfer
/// properties and any painted regions. Returns `(changes, new_top_spline_name)`.
pub fn extrude_to_loft_edits(
    c: &Compiled,
    instance: &str,
    name: &str,
) -> Result<(Vec<fab_model::Change>, String), String> {
    let Some((file, mut sketch, renew)) = sketch_of(c, instance) else {
        return Err("That sketch is no longer on the plate.".into());
    };
    let old = sketch.clone();
    let top_name = sketch.convert_extrude_to_loft(name)?;
    Ok((fab_model::sketch::changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch), top_name))
}

/// Apply a box-modeling edge loop cut (`Ctrl+R`) to sketch solid `name` of `instance`, returning
/// the model changes and the newly created / highlighted loop spline name(s).
pub fn edge_loop_cut_edits(
    c: &Compiled,
    instance: &str,
    name: &str,
    axis: fab::api::EdgeLoopAxis,
    cuts: usize,
) -> Result<(Vec<fab_model::Change>, Vec<String>), String> {
    let Some((file, mut sketch, renew)) = sketch_of(c, instance) else {
        return Err("That sketch is no longer on the plate.".into());
    };
    let old = sketch.clone();
    let model_axis = match axis {
        fab::api::EdgeLoopAxis::Horizontal { span } => fab_model::sketch::EdgeLoopAxis::Horizontal { span },
        fab::api::EdgeLoopAxis::Vertical { edge, opp_edge } => fab_model::sketch::EdgeLoopAxis::Vertical { edge, opp_edge },
    };
    let select_splines = sketch.apply_edge_loop_cut(name, model_axis, cuts)?;
    Ok((
        fab_model::sketch::changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch),
        select_splines,
    ))
}

/// Apply a direct-manipulation cap face transform (`Move`, `Rotate`, or `Scale`) to an extruded
/// or lofted sketch solid `name` in `instance` (`origin`, `frame`, and `op` in sketch-local plate mm).
/// Returns `(changes, has_post_ops)`.
pub fn face_cap_edits(
    c: &Compiled,
    instance: &str,
    name: &str,
    origin: [f64; 3],
    frame: [[f64; 3]; 3],
    op: fab_model::sketch::SketchFaceOp,
) -> Result<Vec<fab_model::Change>, String> {
    let Some((file, mut sketch, renew)) = sketch_of(c, instance) else {
        return Err("That sketch is no longer on the plate.".into());
    };
    let old = sketch.clone();
    sketch.transform_face_cap(name, origin, frame, op)?;
    Ok(fab_model::sketch::changes_preserving_paint(
        &c.strokes,
        instance,
        &file,
        false,
        renew,
        Some(&old),
        &sketch,
    ))
}

/// Inspect whether `(instance, solid_name)` is an editable sketch solid and whether it carries
/// post-op statements (e.g. per-edge fillets/chamfers or pulls).
pub fn sketch_solid_info(c: &Compiled, instance: &str, emitted_solid: &str) -> Option<(String, bool)> {
    let (_, sketch, _) = sketch_of(c, instance)?;
    let stem = emitted_solid.strip_suffix("_done").unwrap_or(emitted_solid);
    let solid = sketch.solids.iter().find(|s| s.name == stem || s.name == emitted_solid)?;
    let supported = matches!(
        solid.make,
        fab_model::sketch::Make::Extrude { .. }
            | fab_model::sketch::Make::Loft { .. }
            | fab_model::sketch::Make::ExtrudeRegion { .. }
            | fab_model::sketch::Make::Wall { .. }
    );
    supported.then(|| (solid.name.clone(), sketch.has_post_ops(&solid.name)))
}

/// Predict the `(instance, solid_name)` pair(s) that a `SketchMake`, `SketchMakeMany`,
/// `SketchLoft`, `AddPrimitive`, or primitive `Add` action will emit so the app can select the
/// newly created 3D solid(s) once the edit commits.
pub fn sketch_make_created(c: &Compiled, action: &PartAction) -> Vec<(String, String)> {
    match action {
        PartAction::AddPrimitive { kind, .. } => {
            let name = next_primitive_name(c, kind.shape_id());
            vec![(name.clone(), name)]
        }
        PartAction::Add { shape } if !crate::demo_part::ADDABLE.iter().any(|(id, ..)| id == shape) => {
            let name = next_primitive_name(c, shape);
            vec![(name.clone(), name)]
        }
        PartAction::SketchMake { instance, make } => {
            let Some((_, mut sketch, _)) = sketch_of(c, instance) else { return Vec::new() };
            push_sketch_make(&mut sketch, make)
                .ok()
                .map(|name| vec![(instance.clone(), name)])
                .unwrap_or_default()
        }
        PartAction::SketchMakeMany { instance, makes } => {
            if makes.is_empty() {
                return Vec::new();
            }
            let mut sketch = match sketch_of(c, instance) {
                Some((_, sketch, _)) => sketch,
                None if c.instance(instance).is_none() => fab_model::sketch::Sketch::default(),
                None => return Vec::new(),
            };
            let mut created = Vec::with_capacity(makes.len());
            for make in makes {
                let Ok(name) = push_sketch_make(&mut sketch, make) else { return Vec::new() };
                created.push((instance.clone(), name));
            }
            created
        }
        PartAction::SketchMakeBatch { batches } => {
            let mut grouped: Vec<(String, Vec<&fab::api::SketchMake>)> = Vec::new();
            for (instance, makes) in batches {
                if makes.is_empty() {
                    continue;
                }
                if let Some((_, list)) = grouped.iter_mut().find(|(i, _)| i == instance) {
                    list.extend(makes.iter());
                } else {
                    grouped.push((instance.clone(), makes.iter().collect()));
                }
            }
            let mut created = Vec::new();
            for (instance, makes) in grouped {
                let mut sketch = match sketch_of(c, &instance) {
                    Some((_, sketch, _)) => sketch,
                    None if c.instance(&instance).is_none() => fab_model::sketch::Sketch::default(),
                    None => return Vec::new(),
                };
                for make in makes {
                    let Ok(name) = push_sketch_make(&mut sketch, make) else { return Vec::new() };
                    created.push((instance.clone(), name));
                }
            }
            created
        }
        PartAction::SketchLoft { splines } => {
            let Some((primary_inst, _)) = splines.first() else { return Vec::new() };
            let Some((_, mut sketch, _)) = sketch_of(c, primary_inst) else { return Vec::new() };
            let mut loft_names = Vec::new();
            let mut seen = Vec::new();
            for pair in splines {
                if seen.contains(pair) { continue; }
                seen.push(pair.clone());
                if &pair.0 == primary_inst {
                    if sketch.spline(&pair.1).is_none() { return Vec::new(); }
                    loft_names.push(pair.1.clone());
                } else {
                    let Some((_, s_sk, _)) = sketch_of(c, &pair.0) else { return Vec::new() };
                    let Some(sp) = s_sk.spline(&pair.1).cloned() else { return Vec::new() };
                    let dest_name = if sketch.spline(&pair.1).is_none() && !sketch.solids.iter().any(|s| s.name == pair.1) {
                        pair.1.clone()
                    } else {
                        sketch.free_name("spline")
                    };
                    sketch.splines.push(fab_model::sketch::Spline { name: dest_name.clone(), ..sp });
                    loft_names.push(dest_name);
                }
            }
            let make = fab::api::SketchMake::Loft {
                of: loft_names,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: None,
            };
            push_sketch_make(&mut sketch, &make)
                .ok()
                .map(|name| vec![(primary_inst.clone(), name)])
                .unwrap_or_default()
        }
        PartAction::SketchSweep { profile, path } => {
            let (p_inst, p_name) = profile;
            let (w_inst, w_name) = path;
            let Some((_, mut sketch, _)) = sketch_of(c, p_inst) else { return Vec::new() };
            if sketch.spline(p_name).is_none() { return Vec::new(); }
            let path_name = if w_inst == p_inst {
                if sketch.spline(w_name).is_none() { return Vec::new(); }
                w_name.clone()
            } else {
                let Some((_, s_sk, _)) = sketch_of(c, w_inst) else { return Vec::new() };
                let Some(sp) = s_sk.spline(w_name).cloned() else { return Vec::new() };
                let dest_name = if sketch.spline(w_name).is_none() && !sketch.solids.iter().any(|s| s.name == *w_name) {
                    w_name.clone()
                } else {
                    sketch.free_name("spline")
                };
                sketch.splines.push(fab_model::sketch::Spline { name: dest_name.clone(), ..sp });
                dest_name
            };
            let make = fab::api::SketchMake::Sweep {
                profile: p_name.clone(),
                path: path_name,
            };
            push_sketch_make(&mut sketch, &make)
                .ok()
                .map(|name| vec![(p_inst.clone(), name)])
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

fn next_primitive_name(c: &Compiled, shape: &str) -> String {
    let taken = |n: &str| c.instance(n).is_some() || c.instances.iter().any(|i| i.script.file == script_file(n));
    (1..).map(|i| format!("{shape}{i}")).find(|n| !taken(n)).unwrap()
}

fn fmt_mm(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    let r = if r.abs() < 1e-9 { 0.0 } else { r };
    if (r - r.round()).abs() < 1e-6 {
        format!("{}mm", r.round() as i64)
    } else {
        format!("{r:.1}mm")
    }
}

/// Build the Splash source for an interactively placed 3D primitive, its model-origin elevation
/// above its base (mm), and an optional non-uniform `[sx, sy, sz]` placement scale when radial
/// primitives are drawn with an elliptical aspect ratio (`rx != ry`).
fn primitive_source(name: &str, kind: fab::api::PrimitiveKind, size: Option<fab::api::PrimitiveSize>) -> (String, f64, Option<[f64; 3]>) {
    use fab::api::{PrimitiveKind, PrimitiveSize};
    let head = fab_model::program::EMPTY;
    let effective = size.unwrap_or_else(|| fab::tools::primitive::default_size(kind));
    let xy_scale = |rx: f64, ry: f64, r_base: f64| -> Option<[f64; 3]> {
        if (rx - ry).abs() <= 1e-3 * r_base.max(1.0) {
            None
        } else {
            let r3 = |v: f64| ((v * 1000.0).round() / 1000.0).clamp(0.01, 100.0);
            Some([r3(rx / r_base), r3(ry / r_base), 1.0])
        }
    };
    match (kind, effective) {
        (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, height }) => {
            let w = width.clamp(1.0, 500.0);
            let d = depth.clamp(1.0, 500.0);
            let h = height.clamp(1.0, 500.0);
            // Model frame is Y-up: [width_X, height_Y, depth_Z].
            // Emit exact B-rep primitive so faces, sharp edges, corner vertices, bevels, and pulls work natively.
            let src = format!(
                "{head}let {name} = m.brep.box({{size: [{} {} {}]}})\nobject({name})\n",
                fmt_mm(w), fmt_mm(h), fmt_mm(d),
            );
            (src, h * 0.5, None)
        }
        (PrimitiveKind::Cylinder, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let rx = radius.clamp(1.0, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(1.0, 250.0);
            let r = rx.max(ry);
            let h = height.unwrap_or(rx + ry).clamp(1.0, 500.0);
            let src = format!(
                "{head}let {name} = m.brep.cylinder({{radius: {} height: {}}})\nobject({name})\n",
                fmt_mm(r), fmt_mm(h),
            );
            (src, h * 0.5, xy_scale(rx, ry, r))
        }
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let rx = radius.clamp(1.0, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(1.0, 250.0);
            let rz = height.map_or((rx + ry) * 0.5, |h| h * 0.5).clamp(1.0, 250.0);
            let r = rx.max(ry).max(rz);
            let src = format!(
                "{head}let {name} = m.brep.sphere({{radius: {}}})\nobject({name})\n",
                fmt_mm(r),
            );
            let scale = if (rx - r).abs() <= 1e-3 * r && (ry - r).abs() <= 1e-3 * r && (rz - r).abs() <= 1e-3 * r {
                None
            } else {
                let r3 = |v: f64| ((v * 1000.0).round() / 1000.0).clamp(0.01, 100.0);
                Some([r3(rx / r), r3(ry / r), r3(rz / r)])
            };
            (src, rz, scale)
        }
        (PrimitiveKind::Cone, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let rx = radius.clamp(1.0, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(1.0, 250.0);
            let r = rx.max(ry);
            let h = height.unwrap_or(rx + ry).clamp(1.0, 500.0);
            let src = format!(
                "{head}let {name} = m.brep.cylinder({{radius: {} top_radius: 0mm height: {}}})\nobject({name})\n",
                fmt_mm(r), fmt_mm(h),
            );
            (src, h * 0.5, xy_scale(rx, ry, r))
        }
        (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y, tube }) => {
            let rx = radius.clamp(1.5, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(1.5, 250.0);
            let major = rx.max(ry);
            let tube = tube.clamp(0.5, (rx.min(ry) * 0.92).max(0.5));
            let src = format!(
                "{head}let {name} = m.brep.torus({{radius: {} tube: {}}})\nobject({name})\n",
                fmt_mm(major), fmt_mm(tube),
            );
            (src, tube, xy_scale(rx, ry, major))
        }
        (PrimitiveKind::Torus, PrimitiveSize::Radial { radius, radius_y, .. }) => {
            let rx = radius.clamp(2.5, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(2.5, 250.0);
            let r = rx.max(ry);
            let (major, tube) = fab::tools::primitive::torus_major_tube(r);
            let src = format!(
                "{head}let {name} = m.brep.torus({{radius: {} tube: {}}})\nobject({name})\n",
                fmt_mm(major), fmt_mm(tube),
            );
            (src, tube, xy_scale(rx, ry, r))
        }
        (PrimitiveKind::Loft, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let rx = radius.clamp(2.0, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(2.0, 250.0);
            let r = rx.max(ry);
            let scale = r / 12.0;
            let r_mid = (7.0 * scale).max(1.0);
            let r_top = (10.0 * scale).max(1.0);
            let h = height.unwrap_or((rx + ry).max(4.0)).clamp(4.0, 500.0);
            let src = format!(
                "{head}let bottom_radius = param({}, min: 1mm, label: \"Bottom radius\", kind: \"radius\")\n\
                 let mid_radius = param({}, min: 1mm, label: \"Mid radius\", kind: \"radius\")\n\
                 let top_radius = param({}, min: 1mm, label: \"Top radius\", kind: \"radius\")\n\
                 let height = param({}, min: 2mm, label: \"Height\", kind: \"length\")\n\
                 let {name} = m.brep.loft({{sections: [\n\
                     Section{{sketch: Circle{{radius: bottom_radius}} at: 0}}\n\
                     Section{{sketch: Circle{{radius: mid_radius}} at: height / 2}}\n\
                     Section{{sketch: Circle{{radius: top_radius}} at: height}}\n\
                 ] plane: @xz}})\n\
                 handle(bottom_radius, Ring{{center: [0 0 0] axis: [0 1 0] radius: bottom_radius}})\n\
                 handle(mid_radius, Ring{{center: [0 height / 2 0] axis: [0 1 0] radius: mid_radius}})\n\
                 handle(top_radius, Ring{{center: [0 height 0] axis: [0 1 0] radius: top_radius}})\n\
                 handle(height, Arrow{{from: [0 0 0] to: [0 height 0]}})\n\
                 object({name})\n",
                fmt_mm(r), fmt_mm(r_mid), fmt_mm(r_top), fmt_mm(h),
            );
            (src, 0.0, xy_scale(rx, ry, r))
        }
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let rx = radius.clamp(2.0, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(2.0, 250.0);
            let r = rx.max(ry);
            let scale = (r / 10.0).max(0.2);
            let tube = (4.0 * scale).clamp(0.8, 40.0);
            let bend = (6.0 * scale).clamp(1.0, 60.0);
            let h = height.unwrap_or(30.0 * scale).clamp(6.0, 500.0);
            let src = format!(
                "{head}let radius = param({}, min: 0.5mm, label: \"Radius\", kind: \"radius\")\n\
                 let bend = param({}, min: 0mm, label: \"Bend\", kind: \"length\")\n\
                 let height = param({}, min: 4mm, label: \"Height\", kind: \"length\")\n\
                 let {name} = m.brep.sweep({{sketch: Circle{{radius: radius}} path: [[0, 0, 0] [0, height / 3, bend] [0, height * 2 / 3, -bend] [0, height, 0]]}})\n\
                 handle(radius, Ring{{center: [0 0 0] axis: [0 1 0] radius: radius}})\n\
                 handle(bend, Arrow{{from: [0 height / 3 0] to: [0 height / 3 bend]}})\n\
                 handle(height, Arrow{{from: [0 0 0] to: [0 height 0]}})\n\
                 object({name})\n",
                fmt_mm(tube), fmt_mm(bend), fmt_mm(h),
            );
            (src, 0.0, xy_scale(rx, ry, r))
        }
        (PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let rx = radius.clamp(2.0, 250.0);
            let ry = radius_y.unwrap_or(rx).clamp(2.0, 250.0);
            let r = rx.max(ry);
            let scale = r / 12.0;
            let r_top = (9.0 * scale).max(1.0);
            let h = height.unwrap_or((rx + ry).max(4.0)).clamp(4.0, 500.0);
            let src = format!(
                "{head}let base_radius = param({}, min: 1mm, label: \"Base radius\", kind: \"radius\")\n\
                 let top_radius = param({}, min: 1mm, label: \"Top radius\", kind: \"radius\")\n\
                 let height = param({}, min: 2mm, label: \"Height\", kind: \"length\")\n\
                 let angle = param(360°, min: 10°, max: 360°, label: \"Angle\", kind: \"angle\")\n\
                 let {name} = m.brep.revolve({{sketch: Polygon{{points: [[0 0] [base_radius 0] [top_radius height] [0 height]]}} angle: angle}})\n\
                 handle(base_radius, Ring{{center: [0 0 0] axis: [0 1 0] radius: base_radius}})\n\
                 handle(top_radius, Ring{{center: [0 height 0] axis: [0 1 0] radius: top_radius}})\n\
                 handle(height, Arrow{{from: [0 0 0] to: [0 height 0]}})\n\
                 object({name})\n",
                fmt_mm(r), fmt_mm(r_top), fmt_mm(h),
            );
            (src, 0.0, xy_scale(rx, ry, r))
        }
        _ => {
            let code = fab_model::program::add_preset(kind.shape_id());
            (format!("{head}let {name} = {code}\nobject({name})\n"), 10.0, None)
        }
    }
}

fn push_sketch_make(sketch: &mut fab_model::sketch::Sketch, make: &fab::api::SketchMake) -> Result<String, String> {
    use fab::api::SketchMake;
    use fab_model::sketch::{Solid, Spline};
    let stem = match make {
        SketchMake::Loft { .. } => "loft",
        SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. } => "extrude",
        SketchMake::Lathe { .. } => "lathe",
        SketchMake::Sweep { .. } => "sweep",
        SketchMake::Wall { sheet: true, .. } => "sheet",
        SketchMake::Wall { .. } => "wall",
    };
    let mut make = to_make(make);
    // a new wall's top rim: a spline of its own (the outline at the top, `sync_rims`)
    if let fab_model::sketch::Make::Wall { of, rim, .. } = &mut make {
        if rim.is_empty() {
            let base = sketch.spline(of).cloned();
            *rim = sketch.free_name("rim");
            if let Some(b) = base {
                sketch.splines.push(Spline { name: rim.clone(), ..b });
            }
        }
    }
    sketch.check(&make)?;
    let name = sketch.free_name(stem);
    sketch.solids.push(Solid { name: name.clone(), make });
    Ok(name)
}

/// A solid's making as the model writes it, from the shell's.
fn to_make(make: &fab::api::SketchMake) -> fab_model::sketch::Make {
    use fab::api::SketchMake as S;
    use fab_model::sketch::Make;
    match make {
        S::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall } => Make::Loft {
            of: of.clone(), top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer,
            wall: wall.map(|w| fab_model::sketch::LoftWall { thickness: w.thickness, outward: w.outward, sheet: w.sheet }),
        },
        S::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => Make::Extrude {
            of: of.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        S::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => Make::ExtrudeRegion {
            z: *z, outer: outer.clone(), holes: holes.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        S::Lathe { of, wall } => Make::Lathe { of: of.clone(), wall: *wall },
        S::Sweep { profile, path } => Make::Sweep { profile: profile.clone(), path: path.clone(), path_3d: Vec::new() },
        S::Wall { of, rim, height, thickness, outward, sheet, taper } => Make::Wall { of: of.clone(), rim: rim.clone(), height: *height, thickness: *thickness, outward: *outward, sheet: *sheet, taper: *taper },
    }
}

/// The shell's view of a solid's making.
pub(crate) fn from_make(make: &fab_model::sketch::Make) -> fab::api::SketchMake {
    use fab::api::SketchMake as S;
    use fab_model::sketch::Make;
    match make {
        Make::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall } => S::Loft {
            of: of.clone(), top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer,
            wall: wall.map(|w| fab::api::LoftWall { thickness: w.thickness, outward: w.outward, sheet: w.sheet }),
        },
        Make::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => S::Extrude {
            of: of.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        Make::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => S::ExtrudeRegion {
            z: *z, outer: outer.clone(), holes: holes.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        Make::Lathe { of, wall } => S::Lathe { of: of.clone(), wall: *wall },
        Make::Sweep { profile, path, .. } => S::Sweep { profile: profile.clone(), path: path.clone() },
        Make::Wall { of, rim, height, thickness, outward, sheet, taper } => S::Wall { of: of.clone(), rim: rim.clone(), height: *height, thickness: *thickness, outward: *outward, sheet: *sheet, taper: *taper },
    }
}

/// The name of object `id` (`instance/object`), which its bodies are named by: its placement's
/// own, else the object's.
fn object_name(instance: Option<&fab_model::program::Instance>, id: &str) -> String {
    let object = split_id(id).map_or(id, |(_, o)| o);
    instance.and_then(|i| i.placed.iter().find(|p| p.object == object)).and_then(|p| p.name.clone()).unwrap_or_else(|| object.to_string())
}

/// Extract sharp crease edges (dihedral > ~28° or boundary) and sharp corner vertices
/// from a placed part's mesh, transformed into the part's model frame (mm) so live poses apply cleanly.
fn extract_sub_topology(mesh: &fab_plate::PartMesh, model_from_printer: &[[f64; 4]; 3]) -> Option<std::sync::Arc<fab::api::PartSubTopology>> {
    if mesh.triangles.is_empty() || mesh.triangles.len() > 20_000 {
        return None;
    }
    use std::collections::HashMap;
    let xf = |p: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|r| {
            model_from_printer[r][0] * p[0]
                + model_from_printer[r][1] * p[1]
                + model_from_printer[r][2] * p[2]
                + model_from_printer[r][3]
        })
    };
    // Weld coincident vertices (1e-3 mm) so hard-normal meshes share adjacency.
    let mut weld_map: HashMap<[i64; 3], usize> = HashMap::with_capacity(mesh.positions.len());
    let mut welded_pts: Vec<[f64; 3]> = Vec::new();
    let mut remap: Vec<usize> = Vec::with_capacity(mesh.positions.len());
    for &p in &mesh.positions {
        let key = [(p[0] * 1000.0).round() as i64, (p[1] * 1000.0).round() as i64, (p[2] * 1000.0).round() as i64];
        let idx = *weld_map.entry(key).or_insert_with(|| {
            let id = welded_pts.len();
            welded_pts.push(xf(p));
            id
        });
        remap.push(idx);
    }
    let mut edge_normals: HashMap<(usize, usize), Vec<[f64; 3]>> = HashMap::with_capacity(mesh.triangles.len() * 2);
    for &[ia, ib, ic] in &mesh.triangles {
        let (Some(&a), Some(&b), Some(&c)) = (remap.get(ia as usize), remap.get(ib as usize), remap.get(ic as usize)) else { continue };
        if a == b || b == c || c == a { continue; }
        let (pa, pb, pc) = (welded_pts[a], welded_pts[b], welded_pts[c]);
        let ab = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let ac = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let n = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-10 { continue; }
        let nu = [n[0] / len, n[1] / len, n[2] / len];
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            let list = edge_normals.entry(key).or_default();
            if list.len() < 4 {
                list.push(nu);
            }
        }
    }
    let mut sharp: Vec<(usize, usize)> = Vec::new();
    for ((u, v), ns) in edge_normals {
        let is_sharp = if ns.len() == 1 {
            true
        } else {
            let mut min_dot = 1.0_f64;
            for i in 0..ns.len() {
                for j in (i + 1)..ns.len() {
                    let d = ns[i][0] * ns[j][0] + ns[i][1] * ns[j][1] + ns[i][2] * ns[j][2];
                    min_dot = min_dot.min(d);
                }
            }
            min_dot < 0.88
        };
        if is_sharp {
            sharp.push((u, v));
        }
    }
    if sharp.is_empty() {
        return None;
    }
    let mut adj: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for (ei, &(u, v)) in sharp.iter().enumerate() {
        adj.entry(u).or_default().push((v, ei));
        adj.entry(v).or_default().push((u, ei));
    }
    let unit_dir = |from: usize, to: usize| -> Option<[f64; 3]> {
        let (a, b) = (welded_pts[from], welded_pts[to]);
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        (l > 1e-9).then_some([d[0] / l, d[1] / l, d[2] / l])
    };
    // Sharp polyline breakpoints: degree != 2, or degree 2 with bend > ~23° (dot > -0.92).
    // Selectable B-rep corner vertices (`vertices`) require >= 3 sharp edges meeting so smooth
    // fillet tangent endpoints (degree 1) and curved-edge tessellation bends never draw bogus dots.
    let mut is_corner: HashMap<usize, bool> = HashMap::with_capacity(adj.len());
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    for (&v, nbrs) in &adj {
        let corner = if nbrs.len() != 2 {
            true
        } else if let (Some(d0), Some(d1)) = (unit_dir(v, nbrs[0].0), unit_dir(v, nbrs[1].0)) {
            let dot = d0[0] * d1[0] + d0[1] * d1[1] + d0[2] * d1[2];
            dot > -0.92
        } else {
            false
        };
        is_corner.insert(v, corner);
        if nbrs.len() >= 3 && vertices.len() < 512 {
            vertices.push(welded_pts[v]);
        }
    }
    // Chain sharp edges through non-corner degree-2 vertices into clean polylines.
    let mut visited = vec![false; sharp.len()];
    let mut edges: Vec<Vec<[f64; 3]>> = Vec::new();
    // Pass 1: start from corner vertices.
    for (&start, nbrs) in &adj {
        if !is_corner.get(&start).copied().unwrap_or(false) {
            continue;
        }
        for &(next, ei) in nbrs {
            if visited[ei] || edges.len() >= 1024 { continue; }
            visited[ei] = true;
            let mut line = vec![welded_pts[start], welded_pts[next]];
            let mut cur = next;
            while !is_corner.get(&cur).copied().unwrap_or(false) {
                let Some(&(n2, ei2)) = adj[&cur].iter().find(|&&(_, e)| !visited[e]) else { break };
                visited[ei2] = true;
                line.push(welded_pts[n2]);
                cur = n2;
            }
            edges.push(line);
        }
    }
    // Pass 2: closed smooth loops (e.g. cylinder / torus rims with no corner vertices).
    for ei in 0..sharp.len() {
        if visited[ei] || edges.len() >= 1024 { continue; }
        visited[ei] = true;
        let (u, v) = sharp[ei];
        let mut line = vec![welded_pts[u], welded_pts[v]];
        let mut cur = v;
        loop {
            let Some(&(n2, ei2)) = adj[&cur].iter().find(|&&(_, e)| !visited[e]) else { break };
            visited[ei2] = true;
            line.push(welded_pts[n2]);
            cur = n2;
            if cur == u { break; }
        }
        edges.push(line);
    }
    Some(std::sync::Arc::new(fab::api::PartSubTopology { edges, vertices }))
}

/// The plate as the panels see it.
pub fn plate_info(c: Option<&Compiled>, ev: &Evaluated, revision: u64) -> PlateInfo {
    let instances: std::collections::HashMap<_, _> = c.into_iter().flat_map(|c| &c.instances).map(|i| (i.name.as_str(), i)).collect();
    let parts = ev
        .plate
        .placed_parts()
        .enumerate()
        .map(|(i, p)| {
            let b = p.bounds();
            let h = ev.placed_handles(i).cloned().unwrap_or_default();
            let report = ev.reports.get(i);
            let excluded = i.checked_sub(ev.plate.parts.len()).and_then(|i| ev.plate.excluded.get(i));
            let instance = split_id(&p.object).map_or(p.object.as_str(), |(i, _)| i);
            let compiled = instances.get(instance);
            let (script, link) = split_link(instance);
            let object = split_id(&p.object).map_or(p.object.as_str(), |(_, o)| o);
            let order = (
                c.and_then(|c| c.instances.iter().position(|i| i.name == instance)).unwrap_or(usize::MAX),
                compiled.and_then(|i| i.placed.iter().position(|placed| placed.object == object)).unwrap_or(usize::MAX),
            );
                let model_from_printer = ev.placed_frame(i).and_then(crate::paint_edit::inverse).unwrap_or([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
                let sub_topology = extract_sub_topology(&p.mesh, &model_from_printer);
                fab::api::PlatePart {
                order,
                printed: excluded.is_none(),
                hidden: h.hidden,
                insert: excluded.is_some_and(|p| p.insert.is_some()),
                embed: excluded.and_then(|p| p.insert.as_ref()).is_some_and(|insert| insert.embed),
                melt: excluded.and_then(|p| p.insert.as_ref()?.melt.as_ref()).map(|m| m.size.clone()).unwrap_or_default(),
                insert_into: excluded.and_then(|p| p.insert.as_ref()).map(|insert| insert.into.clone()).unwrap_or_default(),
                object: p.object.clone(),
                script: compiled.map_or(script, |i| i.script_instance.as_str()).to_string(),
                link: compiled.map_or(link, |i| i.link),
                file: compiled.map(|i| i.script.file.clone()).unwrap_or_default(),
                name: p.name.clone(),
                print_color: ev.part_color(i).unwrap_or_default().to_string(),
                color: p.color,
                paint: ev.placed_paint(i).map(|p| std::sync::Arc::new(fab_plate::paint::PartPaint { colors: p.colors.clone(), tri: Vec::new() })),
                model_from_printer,
                features: std::sync::Arc::new(ev.placed_features(i).map(|f| f.iter().map(|f| fab::api::PaintFeature { name: f.name.clone(), region: f.region.clone(), volume: f.volume }).collect()).unwrap_or_default()),
                // what the views show: a picture's face in its stacks' colours, else the paint
                paint_view: ev.placed_paint(i).filter(|p| [fab_paint_field::Channel::Color, fab_paint_field::Channel::SupportBlock, fab_paint_field::Channel::SupportEnforce].into_iter().any(|c| p.program.has(c))).map(|p| fab::api::PaintView {
                    program: p.shown().clone(),
                    colors: p.palette(),
                    from_printer: p.from_printer,
                    key: p.shown_key(),
                }),
                print: p.print.clone(),
                min_mm: b.min,
                max_mm: b.max,
                origin: origin(ev, i).expect("every placed part has its frame"),
                rotate: h.rotate[2],
                turn: h.rotate,
                scale: h.scale,
                dropped: h.drop,
                arriving: false,
                triangles: p.mesh.triangles.len(),
                engine: match ev.engine(i) {
                    fab_model::eval::Engine::Exact => fab::api::PartEngine::Exact,
                    fab_model::eval::Engine::Field => fab::api::PartEngine::Field,
                    fab_model::eval::Engine::Mesh => fab::api::PartEngine::Mesh,
                },
                imported_mesh: c.is_some_and(|c| fab_ai::printable_tool::is_imported_mesh(c, &p.object)),
                blocking: report.is_some_and(|r| r.blocking()),
                issues: report.map(|r| r.issues.iter().map(|i| i.describe(&ev.machine)).collect()).unwrap_or_default(),
                element: None,
                // a part linked to the host's own geometry, with that geometry's frame of the same
                // name: an insert, or a printed part such as a bare board
                linked: linked_place(ev, i).map(|(key, plate_from_frame)| fab::api::LinkedPlace { key: key.to_string(), plate_from_frame }),
                // the field as a distance: a part scaled by axis has its stretch in its shape
                sdf: ev.placed_field(i).map(|f| {
                    let (shape, key, to_printer, _) = f.distance();
                    fab::api::PartSdf { shape: shape.clone(), to_printer: *to_printer, key: *key }
                }),
                body_of: p.body_of.as_ref().map(|id| (id.clone(), object_name(compiled.copied(), id))),
                // (listed for the printed parts: `i` past them reads none)
                clay_anchor: ev.clay_anchors.get(i).cloned().flatten(),
                sub_topology,
            }
        })
        .collect();
    let bed = &ev.machine.bed;
    let sketches = c.into_iter().flat_map(|c| &c.instances).filter(|i| i.link == 0).flat_map(|i| {
        fab_model::sketch::Sketch::parse(i.script.source()).into_iter().flat_map(|s| s.splines).map(|s| fab::api::SketchSpline {
            instance: i.name.clone(), name: s.name, points: s.points, z: s.z, smooth: s.smooth, closed: s.closed, handles: s.handles,
            shape: s.shape.as_deref().and_then(fab::api::SketchShape::from_text),
            text: s.shape.as_deref().and_then(fab::api::SketchText::from_text),
            plane: s.plane.map(from_model_plane),
            project: s.project.map(from_model_project),
        })
    }).collect();
    let sketch_solids = c.into_iter().flat_map(|c| &c.instances).filter(|i| i.link == 0).flat_map(|i| {
        fab_model::sketch::Sketch::parse(i.script.source()).into_iter().flat_map(|s| s.solids).map(|s| (i.name.clone(), s.name, from_make(&s.make)))
    }).collect();
    let merged_seams = crate::merge::merged_seams(c, ev);
    let mut auto_groups = std::collections::HashSet::new();
    for (i, p) in ev.plate.placed_parts().enumerate() {
        if let Some(h) = ev.placed_handles(i) {
            if h.at.is_none() {
                auto_groups.insert(h.place.as_deref().unwrap_or(p.object.as_str()));
            }
        }
    }
    let auto_arranged = auto_groups.len();
    PlateInfo {
        parts,
        sketches,
        sketch_solids,
        merged_seams,
        arrange_gap: ev.arrange_gap,
        auto_arranged,
        settings: ev.plate.settings.clone(),
        nozzles: ev.machine.nozzles.iter().map(|z| z.name.clone()).collect(),
        colors: ev.colors.clone(),
        machine: ev.machine.name.clone(),
        bed_min: bed.min,
        bed_max: bed.max,
        max_height: ev.machine.max_height,
        context_elements: Vec::new(),
        zone_elements: Vec::new(),
        floor_elements: Vec::new(),
        revision,
        preview: false,
        whole: None,
        whole_active: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_model::{eval::Evaluator, FabModel};
    use fab_plate::machine::Machine;

    fn model(body: &str) -> (FabModel, Evaluator, Compiled, Evaluated) {
        let model = FabModel::with_script("parts", "bracket.cad.splash", &format!("{}{body}", fab_model::program::EMPTY));
        let mut evaluator = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let (c, ev) = model.evaluate(&mut evaluator, None).expect("test model builds");
        (model, evaluator, c, ev)
    }

    fn loop_field(body: &str) -> String {
        format!("let body = m.sdf({{field: fn(p) {{ let i = 0\n{body}\nreturn length(p) - 0.001mm - 0.0000001mm * float(i) }} bounds: [[-0.002mm, -0.002mm, -0.002mm], [0.002mm, 0.002mm, 0.002mm]] cell: 0.001mm}})\nobject(body)\n")
    }

    /// An insert set to print into its part writes `embed: true` in its script, and back; a printed
    /// part is no insert and is left alone.
    #[test]
    fn an_insert_is_set_to_print_into_its_part_and_back() {
        let body = "let Host = m.box({size: [20mm 10mm 20mm]})\nobject(Host)\ninsert(m.box({size: [5mm 3mm 5mm] at: [0 4mm 0]}), name: \"Nut\", into: \"Host\")\n";
        let (mut model, mut evaluator, mut c, mut ev) = model(body);
        let nut = ev.plate.excluded[0].part.object.clone();
        for embed in [true, false] {
            let changes = edits(&c, &ev, &PartAction::SetEmbed { objects: vec![nut.clone(), nut.clone()], embed }).unwrap();
            assert_eq!(changes.len(), 1, "one edit of the insert's statement");
            let (_, update) = model.apply(&mut evaluator, &format!("embed {embed}"), model.head(), &changes, None).expect("the edit builds");
            (c, ev) = update.expect("a new plate");
            assert_eq!(ev.plate.excluded[0].insert.as_ref().map(|i| i.embed), Some(embed), "the plate's insert");
            assert_eq!(plate_info(Some(&c), &ev, 2).parts.iter().find(|p| p.object == nut).map(|p| (p.insert, p.embed)), Some((true, embed)), "the panels' part");
            assert_eq!(model.state().scripts["bracket.cad.splash"].contains("embed: true"), embed, "the script says so");
        }
        let host = ev.plate.parts[0].object.clone();
        assert!(edits(&c, &ev, &PartAction::SetEmbed { objects: vec![host], embed: true }).unwrap().is_empty(), "a printed part is no insert");
    }

    /// A part whose sculpted clay lost its face says so in the parts list: the plate's part
    /// carries the evaluation's anchor status, part for part.
    #[test]
    fn plate_info_propagates_clay_anchor_needs_reanchor() {
        use fab::fab_sdf_engine::makepad_csg_sdf::clay::{AnchorStatus, ReanchorReason, RigidPose};
        let (_, _, c, mut ev) = model("let A = m.box({size: [20mm 10mm 20mm]})\nobject(A)\nlet B = m.box({size: [8mm 8mm 8mm] at: [30mm 0 0]})\nobject(B)\n");
        assert_eq!(ev.clay_anchors, vec![None, None]);
        assert!(plate_info(Some(&c), &ev, 1).parts.iter().all(|p| p.clay_anchor.is_none() && !p.needs_reanchor()), "a part without anchored clay has none");
        let split = AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceSplit, candidates: vec![(3, RigidPose::IDENTITY), (9, RigidPose::IDENTITY)] };
        ev.clay_anchors = vec![Some(AnchorStatus::Bound), Some(split.clone())];
        let info = plate_info(Some(&c), &ev, 2);
        let of = |i: usize| info.parts.iter().find(|p| p.object == ev.plate.parts[i].object).expect("the part is listed");
        assert_eq!((of(0).clay_anchor.as_ref(), of(0).needs_reanchor()), (Some(&AnchorStatus::Bound), false), "bound clay is no warning");
        assert_eq!((of(1).clay_anchor.as_ref(), of(1).needs_reanchor()), (Some(&split), true), "the split face's candidates reach the part");
        ev.clay_anchors[1] = Some(AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceDeleted, candidates: Vec::new() });
        assert!(plate_info(Some(&c), &ev, 3).parts.iter().find(|p| p.object == ev.plate.parts[1].object).unwrap().needs_reanchor(), "a deleted face too");
    }

    /// The plate's floor is the heated bed, the build plate and its face, never a part on it:
    /// what the view leaves out while the camera is under the bed plane, and draws again over it.
    #[test]
    fn the_floor_is_the_bed_the_plate_and_its_face() {
        let (_, _, c, ev) = model("let body = m.box({size: [20mm 12mm 8mm]})\nobject(body)\n");
        let mut state = fab::AppState::default();
        // (Print's view: Design models free of the bed and draws no floor)
        state.ui.modeling = false;
        state.plate = plate_info(Some(&c), &ev, 1);
        state.scene = crate::plate_scene::build(&ev, "floor");
        state.sync_plate_elements();
        let name = |e: &fab::model::ElementId| state.scene.elements[e.index()].name.clone();
        assert_eq!(state.plate.floor_elements.iter().map(name).collect::<Vec<_>>(), ["fab:bed", "fab:plate", "fab:plate-face"]);
        let part = state.plate.parts[0].element.expect("the part's element");
        for (eye_z, floor) in [(0.3, true), (-0.05, false), (0.001, true)] {
            state.view.camera_mut(state.view.lead_plate()).eye.z = eye_z;
            assert!(state.plate.floor_elements.iter().all(|e| state.is_drawn(*e) == floor), "eye at {eye_z} m");
            assert!(state.is_drawn(part), "the part is drawn from either side");
        }
    }

    #[test]
    fn field_loop_issue_clears_after_a_script_edit() {
        let body = loop_field("while i < int(1025.0 + 0.0 * p.x) { i = i + 1 }");
        let (mut model, mut evaluator, c, ev) = model(&body);
        let mut state = fab::AppState::default();
        state.plate = plate_info(Some(&c), &ev, 1);
        let old_field = state.plate.parts[0].sdf.clone().expect("a field part");
        fab::fab_sdf_engine::makepad_csg_sdf::distance(&old_field.shape.root, makepad_csg_math::Vec3d::new(0.0, 0.0, 0.0));
        assert!(old_field.shape.root.loop_stopped(), "the original script reaches the stop");
        state.sync_plate_elements();
        assert_eq!(state.plate.parts[0].issues.len(), 1, "the stopped field has an issue before editing");
        assert!(state.plate.parts[0].issues[0].contains("limit of 1024 passes"));
        let object = state.plate.parts[0].object.clone();

        let edit = Change::Script {
            file: "bracket.cad.splash".into(),
            edit: fab_model::Edit::Program { source: format!("{}{}", fab_model::program::EMPTY, body.replace("1025.0", "2.0")) },
        };
        let (_, update) = model.apply(&mut evaluator, "shorten loop", model.head(), &[edit], None).expect("the script edit builds");
        let (c, ev) = update.expect("editing the script publishes a new plate");
        state.plate = plate_info(Some(&c), &ev, 2);
        state.sync_plate_elements();
        let part = &state.plate.parts[0];
        assert_eq!(part.object, object, "the edit keeps the same part");
        let field = part.sdf.as_ref().expect("the edited part is still a field");
        assert_ne!(field.key, old_field.key, "the edited script replaces the field");
        fab::fab_sdf_engine::makepad_csg_sdf::distance(&field.shape.root, makepad_csg_math::Vec3d::new(0.0, 0.0, 0.0));
        assert!(!field.shape.root.loop_stopped(), "the shortened loop ends normally");
        assert!(old_field.shape.root.loop_stopped(), "an old reader still holds the stopped field");
        assert!(!state.mark_field_loop_stops(), "the old field cannot mark the edited part again");
        assert!(state.plate.parts[0].issues.is_empty(), "the edited part's issue clears");
    }

    #[test]
    fn field_loop_issue_is_marked_without_view_rays() {
        let (_, _, c, ev) = model(&loop_field("loop { i = i + 1\n if i >= int(1025.0 + 0.0 * p.x) { break } }"));
        let mut state = fab::AppState::default();
        state.plate = plate_info(Some(&c), &ev, 1);
        let field = state.plate.parts[0].sdf.as_ref().expect("a field part");
        // A direct field read stands for a slice or proof. No viewport, sync or view action
        // runs: only the method called on print events can publish this issue.
        fab::fab_sdf_engine::makepad_csg_sdf::distance(&field.shape.root, makepad_csg_math::Vec3d::new(0.0, 0.0, 0.0));
        assert!(field.shape.root.loop_stopped(), "the field reader reaches the stop");
        assert!(state.plate.parts[0].issues.is_empty(), "the field flag alone has not marked the part");
        let marks = state.field_loop_marks;
        assert!(state.mark_field_loop_stops(), "the print-event mark publishes the issue by itself");
        assert_eq!(state.field_loop_marks, marks + 1, "the parts list is invalidated");
        assert_eq!(state.plate.parts[0].issues, ["A loop in this part's field stopped at its limit of 1024 passes, so its surface can be wrong. Make the loop end sooner."]);
        assert!(!state.mark_field_loop_stops(), "another print event adds no duplicate");
        assert_eq!(state.plate.parts[0].issues.len(), 1);
        assert_eq!(state.field_loop_marks, marks + 1, "an unchanged issue does not invalidate the rows again");
    }

    /// The Part panel's default Position is the part's origin. Its footprint fields move it by
    /// the difference from the selected anchor. A turn and a scale keep the origin. A scale by
    /// axis is one undo step, which takes the part back to its uniform scale of 1.
    #[test]
    fn position_is_the_parts_origin() {
        use fab::ui::parts::PositionAnchor;
        // The box sits 15 mm off its model origin along X (the plate's X too).
        let (mut model_, mut evaluator, c, ev) = model("let body = m.box({size: [20mm 12mm 20mm] at: [15mm 6mm 0]})\nobject(body)\n");
        let p = &plate_info(Some(&c), &ev, 1).parts[0];
        let o = p.origin;
        assert!((p.center()[0] - o[0] - 15.0).abs() < 1e-6, "{:?} about {o:?}", p.center());
        let object = p.object.clone();
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        let origin_after = |action: PartAction| -> [f64; 3] {
            let d = moves(&ev, &action, false).unwrap()[0].delta;
            std::array::from_fn(|r| d[r][0] * o[0] + d[r][1] * o[1] + d[r][2] * o[2] + d[r][3])
        };
        let to = origin_after(PartAction::Place { object: object.clone(), at: [o[0] + 10.0, o[1] - 4.0], z: None, rotate: p.rotate });
        assert!(near(to, [o[0] + 10.0, o[1] - 4.0, o[2]]), "an origin move must apply both XY deltas: {to:?}");
        let to = origin_after(PositionAnchor::Centre.place_field(p, 0, p.center()[0] + 7.0));
        assert!(near(to, [o[0] + 7.0, o[1], o[2]]), "Centre X must move by the footprint delta and preserve Y: {to:?}");
        let to = origin_after(PositionAnchor::Corner.place_field(p, 1, p.min_mm[1] - 4.0));
        assert!(near(to, [o[0], o[1] - 4.0, o[2]]), "Corner Y must move by the min-corner delta and preserve X: {to:?}");
        let turned = origin_after(PartAction::Place { object: object.clone(), at: [o[0], o[1]], z: None, rotate: 90.0 });
        assert!(near(turned, o), "a turn keeps the Position: {turned:?}");
        // a scale is its `place` scale itself, by axis too
        let batch = edits(&c, &ev, &PartAction::Scale { object, scale: [2.0, 0.5, 1.0] }).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "scale", model_.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let scaled = &plate_info(Some(&c), &ev, 2).parts[0];
        assert!(near(scaled.origin, o), "a scale keeps the Position: {:?}", scaled.origin);
        assert_eq!(scaled.scale, [2.0, 0.5, 1.0]);
        let (_, c, back) = model_.history(&mut evaluator, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        let unscaled = &plate_info(Some(&c), &back, 3).parts[0];
        assert_eq!(unscaled.scale, [1.0; 3], "one undo takes the scale back");
        assert!(near(unscaled.origin, o) && (unscaled.center()[0] - o[0] - 15.0).abs() < 1e-6, "{:?} about {:?}", unscaled.center(), unscaled.origin);
    }

    #[test]
    fn eye_batch_is_one_undo_step_and_excluded_parts_keep_scene_and_move_handles() {
        let (mut model, mut evaluator, _, _) = model("let body = m.box({size: [20mm 12mm 8mm]})\nobject(body)\n");
        let (_, update) = model.apply(&mut evaluator, "clone", model.head(), &[Change::Clone { instance: "bracket".into(), at: Some([240.0, 160.0]) }], None).unwrap();
        let (c, ev) = update.unwrap();
        let plate = plate_info(Some(&c), &ev, 1);
        let action = PartAction::SetPrint { objects: plate.parts.iter().map(|p| p.object.clone()).collect(), print: false };
        let batch = edits(&c, &ev, &action).unwrap();
        assert_eq!(batch.len(), 2);
        let (_, update) = model.apply(&mut evaluator, "eyes", model.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let plate = plate_info(Some(&c), &ev, 2);
        assert_eq!(plate.parts.len(), 2);
        assert!(plate.parts.iter().all(|p| !p.printed));
        assert_eq!(plate.parts.iter().map(|p| p.link).collect::<Vec<_>>(), [0, 1]);
        let scene = crate::plate_scene::build(&ev, "eyes");
        for part in &plate.parts {
            assert!(scene.elements.iter().any(|e| e.name == part.object));
            let at = [part.center()[0] + 10.0, part.center()[1]];
            let moves = moves(&ev, &PartAction::Place { object: part.object.clone(), at, z: None, rotate: 90.0 }, false).unwrap();
            assert_eq!(moves.len(), 1);
            assert_eq!(moves[0].object, part.object);
        }
        let (_, _, back) = model.history(&mut evaluator, model.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(back.plate.parts.len(), 2);
        assert!(back.plate.excluded.is_empty());
    }

    #[test]
    fn duplicates_map_to_clone_and_copy_next_to_the_source() {
        let (mut model, mut evaluator, c, ev) = model("let body = m.box({size: [20mm 12mm 20mm]})\nobject(body)\n");
        let object = ev.plate.parts[0].object.clone();
        let bounds = ev.plate.parts[0].bounds();
        let at = Some([bounds.max[0] + 10.0 + bounds.size()[0] * 0.5, bounds.center()[1]]);
        let linked = edits(&c, &ev, &PartAction::DuplicateLinked { object: object.clone() }).unwrap();
        let copy = edits(&c, &ev, &PartAction::DuplicateCopy { object }).unwrap();
        assert_eq!(linked, vec![Change::Clone { instance: "bracket".into(), at }]);
        assert_eq!(copy, vec![Change::Copy { instance: "bracket".into(), at }]);
        let (_, update) = model.apply(&mut evaluator, "linked", model.head(), &linked, None).unwrap();
        let (c, ev) = update.unwrap();
        let plate = plate_info(Some(&c), &ev, 2);
        assert_eq!(plate.parts.len(), 2);
        assert!(plate.parts.iter().all(|p| p.script == "bracket" && p.file == "bracket.cad.splash"));
        let clone = plate.parts.iter().find(|p| p.link > 0).unwrap();
        assert_eq!(delete_edits(&c, std::slice::from_ref(&clone.object), false).unwrap(), vec![Change::RemoveInstance { instance: clone.object.split('/').next().unwrap().into() }]);
        assert_eq!(delete_edits(&c, std::slice::from_ref(&clone.object), true).unwrap(), vec![Change::RemoveScript { instance: "bracket".into() }]);
        let copy = edits(&c, &ev, &PartAction::DuplicateCopy { object: clone.object.clone() }).unwrap();
        let (_, update) = model.apply(&mut evaluator, "copy", model.head(), &copy, None).unwrap();
        let (c, ev) = update.unwrap();
        let plate = plate_info(Some(&c), &ev, 3);
        assert_eq!(plate.parts.len(), 3);
        let independent = plate.parts.iter().find(|p| p.script != "bracket").unwrap();
        assert_eq!(independent.link, 0);
        assert_ne!(independent.file, "bracket.cad.splash");
    }

    /// Deleting a part takes its print settings box and its own settings off the plate with it,
    /// and one undo brings all of them back.
    #[test]
    fn deleting_a_part_takes_its_boxes_and_settings_with_it() {
        let (mut model, mut evaluator, _, _) = model("let body = m.box({size: [20mm 20mm 20mm]})\nobject(body)\nlet settings1 = m.box({size: [4mm 4mm 4mm]})\nm.settings(settings1, {sparse_infill_density: \"100%\"})\n");
        let own = [Change::Place { instance: "bracket".into(), object: "body".into(), arg: PlaceArg::Settings(vec![("wall_loops".into(), "4".into())]) }];
        let (_, update) = model.apply(&mut evaluator, "own", model.head(), &own, None).unwrap();
        let (c, ev) = update.unwrap();
        let with_both = |ev: &Evaluated| {
            let [part] = &ev.plate.parts[..] else { panic!("one part: {}", ev.plate.parts.len()) };
            assert_eq!(part.paint.as_ref().map(|p| p.settings.len()), Some(1), "its box");
            assert!(part.print.iter().any(|(k, v)| k == "wall_loops" && v == "4"), "its own setting: {:?}", part.print);
        };
        with_both(&ev);
        let batch = delete_edits(&c, &["bracket/body".into()], false).unwrap();
        assert_eq!(batch, [Change::RemoveInstance { instance: "bracket".into() }]);
        let (_, update) = model.apply(&mut evaluator, "delete", model.head(), &batch, None).unwrap();
        let (_, ev) = update.unwrap();
        assert!(ev.plate.parts.is_empty(), "nothing of it stays on the plate");
        let (_, _, back) = model.history(&mut evaluator, model.head(), fab_model::HistoryAction::Undo, None).unwrap();
        with_both(&back);
    }

    #[test]
    fn deleting_one_object_of_an_assembly_keeps_its_siblings() {
        let (_, _, c, _) = model("let body = m.box({size: [20mm 12mm 20mm]})\nlet lid = m.box({size: [20mm 2mm 20mm]})\nobject(body)\nobject(lid)\n");
        assert_eq!(delete_edits(&c, &["bracket/body".into()], false).unwrap(), vec![Change::Place { instance: "bracket".into(), object: "body".into(), arg: PlaceArg::Show(false) }]);
        assert_eq!(delete_edits(&c, &["bracket/lid".into()], true).unwrap(), vec![Change::RemoveScript { instance: "bracket".into() }]);
    }

    #[test]
    fn delete_assembly_body_resolves_emitted_name_and_deduplicates_bodies() {
        let (mut model, mut evaluator, c, ev) = model("let links = for i in 0..2 { m.box({size: [12mm 6mm 5mm] at: [i * 12mm + 6mm 3mm 0]}) }\nlet assembly = m.chain(links)\nobject(links[0], name: \"lattice\")\n");
        let plate = plate_info(Some(&c), &ev, 1);
        assert_eq!(plate.parts.len(), 2);
        let object = plate.parts[1].object.clone();
        assert_ne!(object, "bracket/lattice");
        let expected = vec![Change::RemoveInstance { instance: "bracket".into() }];
        assert_eq!(delete_edits(&c, &[object], false).unwrap(), expected);
        let batch = delete_edits(&c, &plate.parts.iter().map(|p| p.object.clone()).collect::<Vec<_>>(), false).unwrap();
        assert_eq!(batch, expected);
        let (_, update) = model.apply(&mut evaluator, "delete assembly", model.head(), &batch, None).unwrap();
        assert_eq!(update.unwrap().1.plate.placed_parts().count(), 0);
        let (_, _, back) = model.history(&mut evaluator, model.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(back.plate.placed_parts().count(), 2);
    }

    #[test]
    fn delete_multi_object_removes_list_row_and_last_object_removes_script() {
        let (mut model, mut evaluator, c, _) = model("let body = m.box({size: [20mm 12mm 8mm]})\nlet lid = m.box({size: [20mm 12mm 2mm]})\nobject(body)\nobject(lid)\n");
        let original = model.state().clone();
        let batch = delete_edits(&c, &["bracket/body".into()], false).unwrap();
        let (_, update) = model.apply(&mut evaluator, "delete body", model.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let plate = plate_info(Some(&c), &ev, 2);
        assert_eq!(plate.parts.iter().map(|p| p.object.as_str()).collect::<Vec<_>>(), ["bracket/lid"]);
        assert!(model.source("bracket.cad.splash").is_some());
        let batch = delete_edits(&c, &["bracket/lid".into()], false).unwrap();
        assert_eq!(batch, [Change::RemoveInstance { instance: "bracket".into() }]);
        let (_, update) = model.apply(&mut evaluator, "delete last", model.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        assert!(plate_info(Some(&c), &ev, 3).parts.is_empty());
        assert!(model.project().places.is_empty());
        assert!(model.source("bracket.cad.splash").is_none());
        model.history(&mut evaluator, model.head(), fab_model::HistoryAction::Undo, None).unwrap();
        model.history(&mut evaluator, model.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(model.state(), &original);
    }

    #[test]
    fn delete_clone_keeps_base_and_multi_selection_undo_restores_all_links() {
        let (mut model, mut evaluator, _, _) = model("let body = m.box({size: [20mm 12mm 8mm]})\nobject(body)\n");
        model.apply(&mut evaluator, "clone one", model.head(), &[Change::Clone { instance: "bracket".into(), at: None }], None).unwrap();
        let (_, update) = model.apply(&mut evaluator, "clone two", model.head(), &[Change::Clone { instance: "bracket".into(), at: None }], None).unwrap();
        let (c, _) = update.unwrap();
        let batch = delete_edits(&c, &["bracket~1/body".into()], false).unwrap();
        assert_eq!(batch, [Change::RemoveInstance { instance: "bracket~1".into() }]);
        let (_, update) = model.apply(&mut evaluator, "delete clone", model.head(), &batch, None).unwrap();
        let (c, _) = update.unwrap();
        assert!(c.instance("bracket").is_some());
        assert!(c.instance("bracket~2").is_some());
        assert!(model.source("bracket.cad.splash").is_some());
        let before = model.state().clone();
        let steps = model.undo_labels().count();
        let batch = delete_edits(&c, &["bracket/body".into(), "bracket~2/body".into(), "bracket/body".into()], false).unwrap();
        assert_eq!(batch, [Change::RemoveInstance { instance: "bracket~2".into() }, Change::RemoveInstance { instance: "bracket".into() }]);
        model.apply(&mut evaluator, "delete selection", model.head(), &batch, None).unwrap();
        assert_eq!(model.undo_labels().count(), steps + 1);
        assert!(model.source("bracket.cad.splash").is_none());
        model.history(&mut evaluator, model.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(model.state(), &before);
    }

    #[test]
    fn deleting_one_of_two_instances_using_the_same_file_keeps_source() {
        let (mut model, mut evaluator, _, _) = model("let body = m.box({size: [20mm 12mm 8mm]})\nobject(body)\n");
        let (_, update) = model.apply(&mut evaluator, "another reference", model.head(), &[Change::AddInstance { file: "bracket.cad.splash".into(), source: None, name: Some("other".into()), at: None }], None).unwrap();
        let (c, _) = update.unwrap();
        let batch = delete_edits(&c, &["bracket/body".into()], false).unwrap();
        model.apply(&mut evaluator, "delete first reference", model.head(), &batch, None).unwrap();
        assert!(model.source("bracket.cad.splash").is_some());
        assert_eq!(model.project().scripts[0].name, "other");
    }

    #[test]
    fn unresolved_selection_is_an_error_instead_of_a_partial_delete() {
        let (_, _, c, _) = model("let body = m.box({size: [20mm 12mm 8mm]})\nobject(body)\n");
        assert!(delete_edits(&c, &["bracket/body".into(), "missing/body".into()], false).is_err());
    }

    #[test]
    fn deleting_link_geometry_resolves_its_emitted_name() {
        let (mut model, mut evaluator, c, ev) = model("let chain = m.links([[0 0 0] [20mm 0 0]], {size: 6mm bar: 0.8mm})\nobject(chain, name: \"lattice\")\n");
        let plate = plate_info(Some(&c), &ev, 1);
        assert_eq!(plate.parts.len(), 1);
        assert_eq!(plate.parts[0].name, "lattice");
        assert!(plate.parts[0].sdf.is_some(), "Links use the editable GPU field path");
        let batch = delete_edits(&c, std::slice::from_ref(&plate.parts[0].object), false).unwrap();
        assert_eq!(batch, [Change::RemoveInstance { instance: "bracket".into() }]);
        let (_, update) = model.apply(&mut evaluator, "delete links", model.head(), &batch, None).unwrap();
        assert_eq!(update.unwrap().1.plate.placed_parts().count(), 0);
    }

    #[test]
    fn large_delete_selection_is_atomic_instead_of_hitting_the_general_edit_limit() {
        let (model, _, _, _) = model("let body = m.box({size: [2mm 2mm 2mm]})\nobject(body)\n");
        let mut state = model.state().clone();
        let source = state.project.scripts[0].clone();
        state.project.scripts = (0..300).map(|i| fab_model::project::ScriptRef { name: format!("part{i}"), ..source.clone() }).collect();
        let model = FabModel::open("large selection", state);
        let c = model.compile().unwrap();
        let targets = c.instances.iter().map(|i| format!("{}/body", i.name)).collect::<Vec<_>>();
        let batch = delete_edits(&c, &targets, false).unwrap();
        assert_eq!(batch.len(), 300);
        let (state, c) = model.edited(&batch).unwrap();
        assert!(c.instances.is_empty());
        assert!(state.project.places.is_empty());
        assert!(state.scripts.is_empty());
    }

    #[test]
    fn design_view_allows_moving_parts_and_sketches_below_zero_and_drop_restores_plate() {
        use fab::api::{SketchLive, SketchMake, SketchSpline};
        use fab::ui::parts::PositionAnchor;
        use std::sync::atomic::Ordering;

        // 1. Regular 3D part moved below Z = 0 via Position Z (Design view) keeps negative Z across
        //    subsequent XY moves and tilts, and drops back onto Z = 0 via PartAction::Drop.
        let (mut model_, mut evaluator, c, ev) = model("let body = m.box({size: [20mm 20mm 20mm]})\nobject(body)\n");
        let p = &plate_info(Some(&c), &ev, 1).parts[0];
        assert!(p.dropped && p.min_mm[2].abs() < 1e-6);

        let move_z = PositionAnchor::Corner.place_field_in(p, 2, -25.0, true);
        assert!(moves(&ev, &move_z, true).is_none(), "3D Z placement goes through edits to preserve drop: false");
        let batch = edits(&c, &ev, &move_z).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "move-z", model_.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let below = &plate_info(Some(&c), &ev, 2).parts[0];
        assert!(!below.dropped && (below.min_mm[2] - (-25.0)).abs() < 1e-3, "box should sit at Z=-25mm: {:?}", below.min_mm);

        // In Design view (SHOW_BLOCKED = false), a part below Z = 0 is NOT tinted red;
        // in Print/Plate view (SHOW_BLOCKED = true), it IS tinted red.
        let part_color_in = |scene: &fab::model::Scene| {
            let sp = scene.parts.iter().find(|sp| scene.elements[sp.element.0 as usize].name == below.object).unwrap();
            scene.materials[sp.material.0 as usize].base_color
        };
        let orig = ev.plate.parts[0].color;
        crate::plate_scene::SHOW_BLOCKED.store(false, Ordering::Relaxed);
        let design_scene = crate::plate_scene::build(&ev, "design");
        let design_col = part_color_in(&design_scene);
        assert!((design_col[0] - orig[0]).abs() < 1e-4 && (design_col[1] - orig[1]).abs() < 1e-4, "Design scene keeps part colour below Z=0: {design_col:?} vs {orig:?}");
        crate::plate_scene::SHOW_BLOCKED.store(true, Ordering::Relaxed);
        let print_scene = crate::plate_scene::build(&ev, "print");
        crate::plate_scene::SHOW_BLOCKED.store(false, Ordering::Relaxed);
        let print_col = part_color_in(&print_scene);
        assert!(print_col[0] > orig[0] + 0.1 || print_col[1] < orig[1] - 0.1, "Print scene tints below-plate part red: {print_col:?} vs {orig:?}");

        // Subsequent XY move in Design view preserves the negative Z instead of dropping to 0.
        let move_x = PositionAnchor::Origin.place_field_in(below, 0, below.origin[0] + 10.0, true);
        let batch = edits(&c, &ev, &move_x).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "move-x", model_.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let shifted = &plate_info(Some(&c), &ev, 3).parts[0];
        assert!(!shifted.dropped && (shifted.min_mm[2] - (-25.0)).abs() < 1e-3, "XY move in Design keeps Z=-25mm: {:?}", shifted.min_mm);

        // Tilt in Design view while un-dropped preserves the Z center instead of snapping to bed.
        let tilt = PartAction::Tilt { object: shifted.object.clone(), axis: 0, deg: 45.0, pivot: None };
        assert!(moves(&ev, &tilt, true).is_none(), "un-dropped tilt goes through edits");
        assert!(moves(&ev, &tilt, false).is_none(), "un-dropped tilt goes through edits even in Print view");
        let batch = edits(&c, &ev, &tilt).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "tilt", model_.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let tilted = &plate_info(Some(&c), &ev, 4).parts[0];
        assert!(!tilted.dropped && tilted.min_mm[2] < -20.0, "tilted un-dropped part stays below Z=0: {:?}", tilted.min_mm);

        // Drop to plate brings it cleanly back to Z = 0.
        let drop_batch = edits(&c, &ev, &PartAction::Drop { object: tilted.object.clone() }).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "drop", model_.head(), &drop_batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let dropped = &plate_info(Some(&c), &ev, 5).parts[0];
        assert!(dropped.dropped && dropped.min_mm[2].abs() < 1e-3, "Drop rests box on Z=0: {:?}", dropped.min_mm);

        // 1b. Rotating a floor-resting tall box (dropped == true) in Design view keeps it rotated
        //     around its 3D pivot without snapping down to Z = 0, while Print view keeps it on bed.
        let (mut tall_m, mut tall_eval, tall_c, tall_ev) = model("let body = m.box({size: [40mm 100mm 40mm] at: [0 50mm 0]})\nobject(body)\n");
        let tall = &plate_info(Some(&tall_c), &tall_ev, 1).parts[0];
        assert!(tall.dropped && tall.min_mm[2].abs() < 1e-6 && (tall.center()[2] - 50.0).abs() < 1e-3);
        let pivot1 = tall.center();
        let tilt_design = PartAction::Tilt { object: tall.object.clone(), axis: 0, deg: 90.0, pivot: Some(pivot1) };
        assert!(moves(&tall_ev, &tilt_design, false).is_some(), "Print view tilts dropped box via bed-resting PartMove");
        assert!(moves(&tall_ev, &tilt_design, true).is_none(), "Design view tilts dropped box via edits so it never snaps to floor");
        let batch = edits(&tall_c, &tall_ev, &tilt_design).unwrap();
        let (_, update) = tall_m.apply(&mut tall_eval, "design-tilt-1", tall_m.head(), &batch, None).unwrap();
        let (tall_c, tall_ev) = update.unwrap();
        let tilted1 = &plate_info(Some(&tall_c), &tall_ev, 2).parts[0];
        assert!(
            !tilted1.dropped && (tilted1.min_mm[2] - 30.0).abs() < 1e-2 && (tilted1.center()[2] - 50.0).abs() < 1e-2,
            "90° X tilt in Design view must stay centered at Z=50 (bottom Z=30) instead of snapping to floor: min={:?} center={:?}",
            tilted1.min_mm,
            tilted1.center()
        );
        // Second tilt about an explicit off-center gizmo pivot preserves the pivot position exactly.
        let pivot2 = [tilted1.origin[0], tilted1.origin[1], tilted1.center()[2]];
        let tilt2 = PartAction::Tilt { object: tilted1.object.clone(), axis: 1, deg: 45.0, pivot: Some(pivot2) };
        assert!(moves(&tall_ev, &tilt2, true).is_none());
        let batch2 = edits(&tall_c, &tall_ev, &tilt2).unwrap();
        let (_, update2) = tall_m.apply(&mut tall_eval, "design-tilt-2", tall_m.head(), &batch2, None).unwrap();
        let (tall_c, tall_ev) = update2.unwrap();
        let tilted2 = &plate_info(Some(&tall_c), &tall_ev, 3).parts[0];
        assert!(
            !tilted2.dropped && (tilted2.origin[0] - tilted1.origin[0]).abs() < 1e-2 && (tilted2.origin[2] - tilted1.origin[2]).abs() < 1e-2,
            "second tilt about origin-aligned pivot keeps origin stationary and un-dropped: before={:?} after={:?}",
            tilted1.origin,
            tilted2.origin
        );

        // 2. Sketch solid moved below Z = 0 keeps negative Z in both preview and committed edit,
        //    and PartAction::Drop shifts its spline back to Z = 0.
        let base_sketch = fab_model::sketch::Sketch {
            splines: vec![fab_model::sketch::Spline {
                name: "spline1".into(),
                points: vec![[90.0, 90.0], [110.0, 90.0], [110.0, 110.0], [90.0, 110.0]],
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            }],
            solids: vec![fab_model::sketch::Solid {
                name: "ex1".into(),
                make: fab_model::sketch::Make::Extrude {
                    of: "spline1".into(),
                    height: 12.0,
                    top: 0.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [1.0, 1.0],
                    twist: 0.0,
                },
            }],
            tail: Vec::new(),
        };
        let add_sketch = fab_model::sketch::changes("sk1", "sk1.cad.splash", true, false, &base_sketch);
        let (_, update) = model_.apply(&mut evaluator, "add-sk", model_.head(), &add_sketch, None).unwrap();
        let (c, ev) = update.unwrap();
        let moved_spline = SketchSpline {
            instance: "sk1".into(),
            name: "spline1".into(),
            points: vec![[90.0, 90.0], [110.0, 90.0], [110.0, 110.0], [90.0, 110.0]],
            z: -18.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let (_, preview_src) = sketch_preview(&c, &SketchLive { instance: "sk1".into(), splines: vec![moved_spline.clone()], remake: None }).unwrap();
        assert!(preview_src.contains("z: -18mm"), "sketch_preview preserves negative Z:\n{preview_src}");

        let move_sk = PartAction::SketchMove { instance: "sk1".into(), splines: vec![moved_spline], remake: None };
        let batch = edits(&c, &ev, &move_sk).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "move-sk", model_.head(), &batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let info = plate_info(Some(&c), &ev, 6);
        let sk_part = info.parts.iter().find(|p| p.name == "ex1").unwrap();
        assert!((sk_part.min_mm[2] - (-18.0)).abs() < 0.1, "sketch solid moved below Z=0: {:?}", sk_part.min_mm);
        assert!((info.sketches[0].z - (-18.0)).abs() < 1e-6, "sketch spline at -18mm");
        let _ = SketchMake::Loft { of: Vec::new(), top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, wall: None };

        let drop_sk = edits(&c, &ev, &PartAction::Drop { object: sk_part.object.clone() }).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "drop-sk", model_.head(), &drop_sk, None).unwrap();
        let (c, ev) = update.unwrap();
        let info = plate_info(Some(&c), &ev, 7);
        let sk_part = info.parts.iter().find(|p| p.name == "ex1").unwrap();
        assert!(sk_part.min_mm[2].abs() < 0.1 && info.sketches[0].z.abs() < 1e-3, "Drop aligns sketch solid and spline onto Z=0: part={:?} spline_z={}", sk_part.min_mm, info.sketches[0].z);
    }

    #[test]
    fn deleting_extruded_3d_objects_preserves_source_sketch_shapes_and_reextrudes_cleanly() {
        use fab::api::SketchMake;

        let (mut model_, mut evaluator, _, _) = model("let seed = m.box({size: [10mm 10mm 10mm]})\nobject(seed)\n");
        let (_, update) = model_.apply(&mut evaluator, "clear", model_.head(), &[Change::RemoveInstance { instance: "bracket".into() }], None).unwrap();
        let _ = update.unwrap();

        let base_sketch = fab_model::sketch::Sketch {
            splines: vec![
                fab_model::sketch::Spline {
                    name: "spline1".into(),
                    points: vec![[80.0, 80.0], [100.0, 80.0], [100.0, 100.0], [80.0, 100.0]],
                    z: 0.0,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: Some("rect 90 90 20 20 0 4 0".into()),
                    plane: None,
                    project: None,
                },
                fab_model::sketch::Spline {
                    name: "spline2".into(),
                    points: vec![[125.0, 80.0], [145.0, 80.0], [145.0, 100.0], [125.0, 100.0]],
                    z: 0.0,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: Some("rect 135 90 20 20 0 4 0".into()),
                    plane: None,
                    project: None,
                },
            ],
            solids: vec![
                fab_model::sketch::Solid {
                    name: "extrude1".into(),
                    make: fab_model::sketch::Make::Extrude {
                        of: "spline1".into(),
                        height: 15.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
                fab_model::sketch::Solid {
                    name: "extrude2".into(),
                    make: fab_model::sketch::Make::Extrude {
                        of: "spline2".into(),
                        height: 20.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
            ],
            tail: Vec::new(),
        };
        let mut add = fab_model::sketch::changes("sketch1", "sketch1.cad.splash", true, false, &base_sketch);
        // Simulate a stale per-instance param override on extrude1_height to prove deletion clears it cleanly.
        add.push(Change::Param { instance: "sketch1".into(), name: "extrude1_height".into(), value: Some(0.018) });
        let (_, update) = model_.apply(&mut evaluator, "add-sketch", model_.head(), &add, None).unwrap();
        let (c, ev) = update.unwrap();
        let info0 = plate_info(Some(&c), &ev, 1);
        assert_eq!(info0.parts.len(), 2);
        assert_eq!(info0.sketches.len(), 2);

        // 1. Deleting the first extruded 3D object removes only extrude1 while keeping both 2D shapes and extrude2.
        let p1 = info0.parts.iter().find(|p| p.name == "extrude1").unwrap().object.clone();
        let batch1 = delete_edits(&c, &[p1], false).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "delete-ex1", model_.head(), &batch1, None).unwrap();
        let (c, ev) = update.unwrap();
        let info1 = plate_info(Some(&c), &ev, 2);
        assert_eq!(info1.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["extrude2"]);
        assert_eq!(info1.sketches.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["spline1", "spline2"]);
        assert_eq!(info1.sketch_solids.len(), 1);

        // 2. Deleting the last extruded 3D object keeps sketch1 and BOTH 2D shapes intact!
        let p2 = info1.parts.iter().find(|p| p.name == "extrude2").unwrap().object.clone();
        let batch2 = delete_edits(&c, &[p2], false).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "delete-ex2", model_.head(), &batch2, None).unwrap();
        let (c, ev) = update.unwrap();
        let info2 = plate_info(Some(&c), &ev, 3);
        assert!(info2.parts.is_empty(), "all 3D extrusions removed");
        assert!(info2.sketch_solids.is_empty(), "no ghost sketch solids remain");
        assert_eq!(info2.sketches.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["spline1", "spline2"]);
        assert!(model_.source("sketch1.cad.splash").is_some(), "sketch script stays alive for its 2D shapes");

        // 3. Re-extruding spline1 succeeds cleanly and sketch_make_created predicts the new solid name.
        let make_action = PartAction::SketchMake {
            instance: "sketch1".into(),
            make: SketchMake::Extrude {
                of: "spline1".into(),
                height: 12.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        };
        assert_eq!(sketch_make_created(&c, &make_action), vec![("sketch1".to_string(), "extrude1".to_string())]);
        let make_batch = edits(&c, &ev, &make_action).unwrap();
        let (_, update) = model_.apply(&mut evaluator, "re-extrude", model_.head(), &make_batch, None).unwrap();
        let (c, ev) = update.unwrap();
        let info3 = plate_info(Some(&c), &ev, 4);
        assert_eq!(info3.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["extrude1"]);
        assert_eq!(info3.sketches.len(), 2);

        // 4. Undo removes the re-extrusion, and a second Undo restores extrude2 cleanly.
        model_.history(&mut evaluator, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        let (_, c_back, ev_back) = model_.history(&mut evaluator, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        let info_back = plate_info(Some(&c_back), &ev_back, 5);
        assert_eq!(info_back.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["extrude2"]);
        assert_eq!(info_back.sketches.len(), 2);

        // 5. Explicit "Delete script" (scripts: true) still removes the whole script when asked.
        let p_ex2 = info_back.parts[0].object.clone();
        assert_eq!(delete_edits(&c_back, &[p_ex2], true).unwrap(), vec![Change::RemoveScript { instance: "sketch1".into() }]);

        // 6. Deleting an ExtrudeRegion solid from a sketch with ZERO splines removes the empty sketch instance cleanly.
        let region_only = fab_model::sketch::Sketch {
            splines: Vec::new(),
            solids: vec![fab_model::sketch::Solid {
                name: "extrude1".into(),
                make: fab_model::sketch::Make::ExtrudeRegion {
                    z: 0.0,
                    outer: vec![[40.0, 40.0], [60.0, 40.0], [60.0, 60.0], [40.0, 60.0]],
                    holes: Vec::new(),
                    height: 10.0,
                    top: 0.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [1.0, 1.0],
                    twist: 0.0,
                },
            }],
            tail: Vec::new(),
        };
        let add_reg = fab_model::sketch::changes("reg1", "reg1.cad.splash", true, false, &region_only);
        let (_, update) = model_.apply(&mut evaluator, "add-reg", model_.head(), &add_reg, None).unwrap();
        let (c_reg, ev_reg) = update.unwrap();
        let reg_part = plate_info(Some(&c_reg), &ev_reg, 6).parts.into_iter().find(|p| p.script == "reg1").unwrap().object;
        assert_eq!(delete_edits(&c_reg, &[reg_part], false).unwrap(), vec![Change::RemoveInstance { instance: "reg1".into() }]);
    }

    #[test]
    fn cross_sketch_loft_and_2d_3d_object_arrays_commit_and_undo_atomically() {
        // 1. Cross-sketch Loft imports spline from sketch2 into sketch1, builds solid, removes empty sketch2.
        let (mut model_, mut eval, _, _) = model("let body = m.box({size: [16mm 10mm 16mm]})\nobject(body)\n");
        let sq1 = fab_model::sketch::Sketch {
            splines: vec![fab_model::sketch::Spline {
                name: "spline1".into(),
                points: vec![[30.0, 30.0], [50.0, 30.0], [50.0, 50.0], [30.0, 50.0]],
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            }],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let sq2 = fab_model::sketch::Sketch {
            splines: vec![fab_model::sketch::Spline {
                name: "spline1".into(),
                points: vec![[35.0, 35.0], [45.0, 35.0], [45.0, 45.0], [35.0, 45.0]],
                z: 18.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            }],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let mut init = fab_model::sketch::changes("sk1", "sk1.cad.splash", true, false, &sq1);
        init.extend(fab_model::sketch::changes("sk2", "sk2.cad.splash", true, false, &sq2));
        let (_, upd) = model_.apply(&mut eval, "two-sketches", model_.head(), &init, None).unwrap();
        let (c, ev) = upd.unwrap();

        let loft_act = PartAction::SketchLoft {
            splines: vec![("sk1".into(), "spline1".into()), ("sk2".into(), "spline1".into())],
        };
        assert_eq!(sketch_make_created(&c, &loft_act), vec![("sk1".into(), "loft1".into())]);
        let loft_batch = edits(&c, &ev, &loft_act).expect("cross-sketch loft edits");
        let (_, upd) = model_.apply(&mut eval, "cross-loft", model_.head(), &loft_batch, None).unwrap();
        let (c, ev) = upd.unwrap();
        assert!(ev.warnings.is_empty(), "cross-sketch loft warnings: {:?}", ev.warnings);
        assert!(c.instance("sk2").is_none(), "empty secondary sketch cleaned up");
        let loft_p = ev.plate.placed_parts().find(|p| p.name == "loft1").expect("loft1 emitted");
        assert!((loft_p.bounds().max[2] - 18.0).abs() < 0.25);

        // 1b. Cross-sketch Sweep imports open path spline from sk4 into sk3, builds solid, cleans up empty sk4.
        let prof_sk = fab_model::sketch::Sketch {
            splines: vec![fab_model::sketch::Spline {
                name: "spline1".into(),
                points: vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0], [0.0, 6.0]],
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            }],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let path_sk = fab_model::sketch::Sketch {
            splines: vec![fab_model::sketch::Spline {
                name: "spline1".into(),
                points: vec![[80.0, 0.0], [95.0, 10.0], [110.0, 0.0]],
                z: 4.0,
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            }],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let mut sw_init = fab_model::sketch::changes("sk3", "sk3.cad.splash", true, false, &prof_sk);
        sw_init.extend(fab_model::sketch::changes("sk4", "sk4.cad.splash", true, false, &path_sk));
        let (_, upd) = model_.apply(&mut eval, "two-sweep-sketches", model_.head(), &sw_init, None).unwrap();
        let (c_sw, ev_sw) = upd.unwrap();
        let sweep_act = PartAction::SketchSweep {
            profile: ("sk3".into(), "spline1".into()),
            path: ("sk4".into(), "spline1".into()),
        };
        assert_eq!(sketch_make_created(&c_sw, &sweep_act), vec![("sk3".into(), "sweep1".into())]);
        let sweep_batch = edits(&c_sw, &ev_sw, &sweep_act).expect("cross-sketch sweep edits");
        let (_, upd) = model_.apply(&mut eval, "cross-sweep", model_.head(), &sweep_batch, None).unwrap();
        let (c, ev) = upd.unwrap();
        assert!(ev.warnings.is_empty(), "cross-sketch sweep warnings: {:?}", ev.warnings);
        assert!(c.instance("sk4").is_none(), "empty secondary sweep sketch cleaned up");
        assert!(ev.plate.placed_parts().any(|p| p.object == "sk3/sweep1"), "sweep1 emitted");

        // 2. 2D SketchArray (2x2 grid + circular rotated copy) in one undoable batch.
        let arr2d = PartAction::SketchArray {
            instance: "sk1".into(),
            splines: vec!["spline1".into()],
            pivot: [40.0, 40.0],
            copies: vec![([30.0, 0.0], 0.0, 0.0), ([0.0, 30.0], 5.0, 90.0)],
        };
        let b2d = edits(&c, &ev, &arr2d).expect("2d array edits");
        let (_, upd) = model_.apply(&mut eval, "array-2d", model_.head(), &b2d, None).unwrap();
        let (c, ev) = upd.unwrap();
        let (_, sk1_after, _) = sketch_of(&c, "sk1").unwrap();
        assert_eq!(sk1_after.splines.len(), 4, "original 2 splines + 2 arrayed copies");
        assert!((sk1_after.splines[3].z - 5.0).abs() < 1e-6, "z offset preserved on 2D array copy");

        // 3. 3D ObjectArray (Line + Z lift + Circular rotation around pivot) in one undoable batch.
        let box_obj = "bracket/body".to_string();
        let box_part = ev.plate.placed_parts().find(|p| p.object == box_obj).unwrap();
        let bc = box_part.bounds().center();
        let arr3d = PartAction::ObjectArray {
            objects: vec![box_obj.clone()],
            pivot: [bc[0] - 30.0, bc[1], bc[2]],
            copies: vec![([25.0, 0.0, 12.0], [0.0, 0.0, 0.0]), ([0.0, 0.0, 0.0], [0.0, 0.0, 90.0])],
            full_copy: false,
        };
        let b3d = edits(&c, &ev, &arr3d).expect("3d array edits");
        assert_eq!(b3d.len(), 2);
        let (_, upd) = model_.apply(&mut eval, "array-3d", model_.head(), &b3d, None).unwrap();
        let (_, ev3d) = upd.unwrap();
        assert!(ev3d.warnings.is_empty(), "3d array warnings: {:?}", ev3d.warnings);
        let clones: Vec<_> = ev3d.plate.placed_parts().filter(|p| p.object.starts_with("bracket~")).collect();
        assert_eq!(clones.len(), 2, "2 linked 3D array copies created");
        assert!((clones[0].bounds().min[2] - 12.0).abs() < 0.25, "3D Z step honored without dropping to bed: {:?}", clones[0].bounds());
        let c1 = clones[1].bounds().center();
        assert!((c1[0] - (bc[0] - 30.0)).abs() < 0.5 && (c1[1] - (bc[1] + 30.0)).abs() < 0.5, "90° circular copy orbits pivot cleanly: {c1:?} vs base {bc:?}");

        // One undo removes all 3D array copies cleanly.
        let (_, _, ev_undo) = model_.history(&mut eval, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(ev_undo.plate.placed_parts().filter(|p| p.object.starts_with("bracket~")).count(), 0);

        // 4. MakeReal converts linked instances in-place into independent full copies (preserving Z/position) and undoes in one step.
        let (c3d, ev3d_again) = model_.apply(&mut eval, "array-3d-2", model_.head(), &b3d, None).unwrap().1.unwrap();
        let clone_objs: Vec<String> = ev3d_again.plate.placed_parts()
            .filter(|p| p.object.starts_with("bracket~"))
            .map(|p| p.object.clone())
            .collect();
        assert_eq!(clone_objs.len(), 2);
        let b_real = edits(&c3d, &ev3d_again, &PartAction::MakeReal { objects: vec![clone_objs[0].clone()] }).expect("make real edits");
        assert_eq!(b_real.len(), 1);
        let (_, upd_real) = model_.apply(&mut eval, "make-real", model_.head(), &b_real, None).unwrap();
        let (_, ev_real) = upd_real.unwrap();
        assert_eq!(ev_real.plate.placed_parts().filter(|p| p.object.starts_with("bracket~")).count(), 1, "one linked sibling remains");
        let real_copy = ev_real.plate.placed_parts().find(|p| p.object.starts_with("bracket_")).expect("converted in-place to independent script");
        assert!((real_copy.bounds().min[2] - 12.0).abs() < 0.25, "MakeReal preserves exact Z position");
        let (_, _, ev_real_undo) = model_.history(&mut eval, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(ev_real_undo.plate.placed_parts().filter(|p| p.object.starts_with("bracket~")).count(), 2, "Undo restores linked instance");
        let (_, c_back, ev_undo) = model_.history(&mut eval, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();

        // 5. Full-copy 3D ObjectArray creates independent scripts (link == 0) and undoes in one step.
        let arr_full = PartAction::ObjectArray {
            objects: vec![box_obj],
            pivot: bc,
            copies: vec![([0.0, 0.0, 22.0], [0.0, 0.0, 0.0]), ([30.0, 0.0, 22.0], [0.0, 0.0, 0.0])],
            full_copy: true,
        };
        let bfull = edits(&c_back, &ev_undo, &arr_full).expect("3d full-copy array edits");
        assert_eq!(bfull.len(), 2);
        assert!(bfull.iter().all(|ch| matches!(ch, Change::CopyPlaced { .. })));
        let (_, upd_full) = model_.apply(&mut eval, "array-3d-full", model_.head(), &bfull, None).unwrap();
        let (_, ev_full) = upd_full.unwrap();
        let indep: Vec<_> = ev_full.plate.placed_parts().filter(|p| p.object.starts_with("bracket_")).collect();
        assert_eq!(indep.len(), 2, "2 independent full-copy scripts created");
        assert!((indep[0].bounds().min[2] - 22.0).abs() < 0.25, "full copy preserves Z stacking");
        let (_, _, ev_full_undo) = model_.history(&mut eval, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(ev_full_undo.plate.placed_parts().filter(|p| p.object.starts_with("bracket_")).count(), 0);
    }

    #[test]
    fn arrange_drops_submerged_and_floating_parts_and_packs_transformed_footprints() {
        let (mut model_, mut eval, c, ev) = model(
            "let sunk = m.box({size: [20mm 20mm 20mm]})\n\
             let lifted = m.box({size: [20mm 20mm 20mm]})\n\
             let tall = m.box({size: [20mm 80mm 20mm]})\n\
             object(sunk)\n\
             object(lifted)\n\
             object(tall)\n",
        );
        // Submerge `sunk` below Z = 0, float `lifted` above Z = 0, and lay `tall` flat along Y
        // (and scale it up) with `drop: false`, matching merged / Design-moved / 3D-arrayed parts.
        let setup = vec![
            Change::Place { instance: "bracket".into(), object: "sunk".into(), arg: PlaceArg::At(Some([100.0, 100.0])) },
            Change::Place { instance: "bracket".into(), object: "sunk".into(), arg: PlaceArg::Z(-15.0) },
            Change::Place { instance: "bracket".into(), object: "sunk".into(), arg: PlaceArg::Drop(false) },
            Change::Place { instance: "bracket".into(), object: "lifted".into(), arg: PlaceArg::At(Some([100.0, 100.0])) },
            Change::Place { instance: "bracket".into(), object: "lifted".into(), arg: PlaceArg::Z(35.0) },
            Change::Place { instance: "bracket".into(), object: "lifted".into(), arg: PlaceArg::Drop(false) },
            Change::Place { instance: "bracket".into(), object: "tall".into(), arg: PlaceArg::At(Some([100.0, 100.0])) },
            Change::Place { instance: "bracket".into(), object: "tall".into(), arg: PlaceArg::Rotate([90.0, 0.0, 0.0]) },
            Change::Place { instance: "bracket".into(), object: "tall".into(), arg: PlaceArg::Scale([1.5, 1.5, 1.5]) },
            Change::Place { instance: "bracket".into(), object: "tall".into(), arg: PlaceArg::Z(-10.0) },
            Change::Place { instance: "bracket".into(), object: "tall".into(), arg: PlaceArg::Drop(false) },
        ];
        let _ = (&c, &ev);
        let (_, upd) = model_.apply(&mut eval, "setup-off-plate", model_.head(), &setup, None).unwrap();
        let (c, ev) = upd.unwrap();
        let before_info = plate_info(Some(&c), &ev, 2);
        assert!(before_info.parts.iter().any(|p| p.min_mm[2] < -5.0 && !p.dropped), "sunk part starts below bed");
        assert!(before_info.parts.iter().any(|p| p.min_mm[2] > 20.0 && !p.dropped), "lifted part starts above bed");

        // Arrange must pack every part cleanly on the bed in X, Y, AND drop each onto Z = 0.
        let batch = edits(&c, &ev, &PartAction::Arrange).expect("arrange edits");
        let (_, upd) = model_.apply(&mut eval, "arrange", model_.head(), &batch, None).unwrap();
        let (c_arr, ev_arr) = upd.unwrap();
        let info = plate_info(Some(&c_arr), &ev_arr, 3);
        assert_eq!(info.parts.len(), 3);
        assert_eq!(info.auto_arranged, 3, "Arrange marks all 3 objects as auto-arranged");
        let bed = ev_arr.machine.bed;
        for (i, p) in info.parts.iter().enumerate() {
            assert!(p.dropped, "arranged part {} must be dropped onto plate", p.object);
            assert!(p.min_mm[2].abs() < 1e-3, "arranged part {} must sit on Z=0, got {:?}", p.object, p.min_mm);
            assert!(p.min_mm[0] >= bed.min[0] && p.max_mm[0] <= bed.max[0], "part {} within bed X: {:?}", p.object, (p.min_mm[0], p.max_mm[0]));
            assert!(p.min_mm[1] >= bed.min[1] && p.max_mm[1] <= bed.max[1], "part {} within bed Y: {:?}", p.object, (p.min_mm[1], p.max_mm[1]));
            assert!(p.issues.is_empty(), "arranged part {} has no bed issues: {:?}", p.object, p.issues);
            for other in &info.parts[(i + 1)..] {
                let sep_x = (p.min_mm[0] - other.max_mm[0]).max(other.min_mm[0] - p.max_mm[0]);
                let sep_y = (p.min_mm[1] - other.max_mm[1]).max(other.min_mm[1] - p.max_mm[1]);
                assert!(sep_x >= 7.9 || sep_y >= 7.9, "arranged parts {} and {} must keep arrange gap (transformed bounds): sep=({sep_x:.2}, {sep_y:.2})", p.object, other.object);
            }
        }
        // Verify `tall` (rotated 90° about X and scaled 1.5x -> 30×120×30mm) kept its transformed size on the bed.
        let tall_p = info.parts.iter().find(|p| p.object.ends_with("/tall")).unwrap();
        let tall_size = [tall_p.max_mm[0] - tall_p.min_mm[0], tall_p.max_mm[1] - tall_p.min_mm[1], tall_p.max_mm[2] - tall_p.min_mm[2]];
        assert!((tall_size[0] - 30.0).abs() < 1e-3 && (tall_size[1] - 120.0).abs() < 1e-3 && (tall_size[2] - 30.0).abs() < 1e-3, "tall keeps transformed dimensions: {tall_size:?}");

        // PinArranged pins every auto-arranged part in place and clears `auto_arranged` to 0.
        let pin_batch = edits(&c_arr, &ev_arr, &PartAction::PinArranged).expect("pin arranged edits");
        let (_, upd_pin) = model_.apply(&mut eval, "pin-arranged", model_.head(), &pin_batch, None).unwrap();
        let (c_pin, ev_pin) = upd_pin.unwrap();
        let pin_info = plate_info(Some(&c_pin), &ev_pin, 4);
        assert_eq!(pin_info.auto_arranged, 0, "PinArranged clears auto_arranged count to 0");
        for (before_p, after_p) in info.parts.iter().zip(&pin_info.parts) {
            assert!(
                (before_p.origin[0] - after_p.origin[0]).abs() < 1e-2 && (before_p.origin[1] - after_p.origin[1]).abs() < 1e-2,
                "PinArranged must preserve {} position: {:?} -> {:?}",
                before_p.object,
                before_p.origin,
                after_p.origin,
            );
        }

        // Undo PinArranged restores auto_arranged == 3, and second Undo restores off-plate placement.
        let (_, c_u1, ev_u1) = model_.history(&mut eval, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(plate_info(Some(&c_u1), &ev_u1, 5).auto_arranged, 3);
        let (_, c_undo, ev_undo) = model_.history(&mut eval, model_.head(), fab_model::HistoryAction::Undo, None).unwrap();
        let undo_info = plate_info(Some(&c_undo), &ev_undo, 6);
        assert!(undo_info.parts.iter().any(|p| p.min_mm[2] < -5.0 && !p.dropped), "undo restores below-bed placement");
    }

    #[test]
    fn sketch_remake_commits_bevel_and_skips_noop_edits() {
        let mut sk = fab_model::sketch::Sketch::default();
        sk.splines.push(fab_model::sketch::Spline {
            name: "spline1".into(),
            points: vec![[80.0, 80.0], [120.0, 80.0], [120.0, 120.0], [80.0, 120.0]],
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            plane: None,
            project: None,
        });
        sk.solids.push(fab_model::sketch::Solid {
            name: "extrude1".into(),
            make: fab_model::sketch::Make::Extrude {
                of: "spline1".into(),
                height: 24.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        });
        let mut model_ = FabModel::with_script("parts", "sketch1.cad.splash", &sk.source());
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let (c, ev) = model_.evaluate(&mut eval, None).expect("sketch builds");

        // Re-submitting the already-committed SketchMake emits no edits (no no-op undo entry).
        let same = fab::api::SketchMake::Extrude {
            of: "spline1".into(),
            height: 24.0,
            top: 0.0,
            bottom: 0.0,
            top_chamfer: false,
            bottom_chamfer: false,
            taper: [1.0, 1.0],
            twist: 0.0,
        };
        let noop = edits(&c, &ev, &PartAction::SketchRemake {
            instance: "sketch1".into(),
            name: "extrude1".into(),
            make: same,
        })
        .expect("noop sketch remake succeeds");
        assert!(noop.is_empty(), "unchanged SketchRemake writes no undo step");

        // Committing a top chamfer + bottom bevel edits the script and persists in `plate_info`.
        let beveled = fab::api::SketchMake::Extrude {
            of: "spline1".into(),
            height: 24.0,
            top: 3.5,
            bottom: 2.0,
            top_chamfer: true,
            bottom_chamfer: false,
            taper: [1.0, 1.0],
            twist: 0.0,
        };
        let changes = edits(&c, &ev, &PartAction::SketchRemake {
            instance: "sketch1".into(),
            name: "extrude1".into(),
            make: beveled.clone(),
        })
        .expect("bevel sketch remake succeeds");
        assert!(!changes.is_empty(), "changed SketchRemake produces edits");
        let (_, upd) = model_.apply(&mut eval, "bevel extrude", model_.head(), &changes, None).expect("bevel builds");
        let (c2, ev2) = upd.expect("new plate");
        let info = plate_info(Some(&c2), &ev2, 2);
        assert!(
            info.sketch_solids.iter().any(|(i, n, m)| i == "sketch1" && n == "extrude1" && *m == beveled),
            "committed bevel/chamfer persists in plate_info: {:?}",
            info.sketch_solids
        );
        let noop2 = edits(&c2, &ev2, &PartAction::SketchRemake {
            instance: "sketch1".into(),
            name: "extrude1".into(),
            make: beveled,
        })
        .expect("second identical remake succeeds");
        assert!(noop2.is_empty(), "re-committing identical bevel writes no undo step");
    }

    #[test]
    fn add_primitive_builds_sized_solids_predicts_selection_and_exposes_parameter_handles() {
        use fab::api::{PrimitiveKind, PrimitiveSize};
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);

        let cases = [
            (PrimitiveKind::Box, Some(PrimitiveSize::Box { width: 42.0, depth: 26.0, height: 34.0 }), 0.0, [42.0, 26.0, 34.0], 3),
            (PrimitiveKind::Cylinder, Some(PrimitiveSize::Radial { radius: 15.0, radius_y: None, height: Some(30.0) }), 0.0, [30.0, 30.0, 30.0], 2),
            (PrimitiveKind::Cylinder, Some(PrimitiveSize::Radial { radius: 20.0, radius_y: Some(10.0), height: Some(30.0) }), 0.0, [40.0, 20.0, 30.0], 2),
            (PrimitiveKind::Sphere, Some(PrimitiveSize::Radial { radius: 14.0, radius_y: None, height: None }), 20.0, [28.0, 28.0, 28.0], 1),
            (PrimitiveKind::Sphere, Some(PrimitiveSize::Radial { radius: 20.0, radius_y: Some(10.0), height: Some(12.0) }), 0.0, [40.0, 20.0, 12.0], 1),
            (PrimitiveKind::Cone, None, 0.0, [24.0, 24.0, 24.0], 3),
            (PrimitiveKind::Torus, Some(PrimitiveSize::Torus { radius: 16.0, radius_y: None, tube: 5.0 }), 0.0, [42.0, 42.0, 10.0], 2),
            (PrimitiveKind::Torus, Some(PrimitiveSize::Torus { radius: 20.0, radius_y: Some(12.0), tube: 4.0 }), 0.0, [48.0, 28.8, 8.0], 2),
            (PrimitiveKind::Loft, None, 0.0, [24.0, 24.0, 24.0], 4),
            (PrimitiveKind::Sweep, None, 0.0, [8.0, 22.5, 37.0], 3),
            (PrimitiveKind::Revolve, None, 0.0, [24.0, 24.0, 24.0], 4),
        ];

        for (kind, size, z, expected_extent, min_handles) in cases {
            let mut model = FabModel::load("empty", "use mod.fab.*\n", Default::default()).unwrap();
            let (c0, ev0) = model.evaluate(&mut eval, None).unwrap();
            let action = PartAction::AddPrimitive { kind, at: [140.0, 120.0], z, size, plane: None };
            let predicted = sketch_make_created(&c0, &action);
            assert_eq!(predicted.len(), 1, "{kind:?}: predicted created object");

            let changes = edits(&c0, &ev0, &action).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            let (_, upd) = model.apply(&mut eval, "add primitive", model.head(), &changes, None)
                .unwrap_or_else(|e| panic!("{kind:?} apply failed: {e}"));
            let (c1, ev1) = upd.expect("updated plate");
            assert_eq!(ev1.plate.parts.len(), 1, "{kind:?}: one part on plate");

            let resolved = crate::clipboard::resolve_part_ids(&c1, &predicted);
            assert_eq!(resolved, vec![ev1.plate.parts[0].object.clone()], "{kind:?}: predicted id resolves for auto-selection");

            let b = ev1.plate.parts[0].bounds();
            assert!((b.min[2] - z).abs() < 1.5, "{kind:?}: base z={} expected ~{z}", b.min[2]);
            let mut got = [b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]];
            let mut want = expected_extent;
            got.sort_by(f64::total_cmp);
            want.sort_by(f64::total_cmp);
            for (g, w) in got.iter().zip(want) {
                assert!((g - w).abs() < 2.5, "{kind:?}: bounds extent {got:?} vs wanted {want:?}");
            }

            let params = fab_model::params::model(&c1, &ev1);
            assert_eq!(params.len(), 1, "{kind:?}: params entry");
            let handles: Vec<&str> = params[0].params.iter().filter(|p| p.anchor.is_some()).map(|p| p.label.as_str()).collect();
            assert!(
                handles.len() >= min_handles,
                "{kind:?}: expected at least {min_handles} interactive 3D parameter handles, got {}: {handles:?}",
                handles.len()
            );
        }

        // Front XZ plane placement: a cylinder (R=10, H=20) placed at local [0, 0] on Front XZ
        // (origin = [175, 160, 0], normal = -Y) rests flush on Y=160 and extends to Y=140.
        let mut model = FabModel::load("empty", "use mod.fab.*\n", Default::default()).unwrap();
        let (c0, ev0) = model.evaluate(&mut eval, None).unwrap();
        let front = fab::api::SketchPlane {
            origin: [175.0, 160.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        let action = PartAction::AddPrimitive {
            kind: PrimitiveKind::Cylinder,
            at: [0.0, 20.0],
            z: 0.0,
            size: Some(PrimitiveSize::Radial { radius: 10.0, radius_y: None, height: Some(20.0) }),
            plane: Some(front),
        };
        let changes = edits(&c0, &ev0, &action).unwrap();
        let (_, upd) = model.apply(&mut eval, "add front cylinder", model.head(), &changes, None).unwrap();
        let (_, ev1) = upd.expect("updated plate");
        let b = ev1.plate.parts[0].bounds();
        assert!((b.min[0] - 165.0).abs() < 1.0 && (b.max[0] - 185.0).abs() < 1.0, "front cyl X: {b:?}");
        assert!((b.min[1] - 140.0).abs() < 1.0 && (b.max[1] - 160.0).abs() < 1.0, "front cyl Y: {b:?}");
        assert!((b.min[2] - 10.0).abs() < 1.0 && (b.max[2] - 30.0).abs() < 1.0, "front cyl Z: {b:?}");
    }

    #[test]
    fn duplicate_parts_creates_linked_instances_for_single_repeated_multi_and_partial_sketch() {
        let (mut m, mut eval, _c0, _ev0) = model("let body = m.box({size: [20mm 14mm 12mm]})\nobject(body)\n");
        // Lift the base part to origin Z=18mm (drop: false) to ensure 3D elevation is preserved.
        let lift = vec![
            Change::Place { instance: "bracket".into(), object: "body".into(), arg: PlaceArg::At(Some([100.0, 100.0])) },
            Change::Place { instance: "bracket".into(), object: "body".into(), arg: PlaceArg::Z(18.0) },
            Change::Place { instance: "bracket".into(), object: "body".into(), arg: PlaceArg::Drop(false) },
        ];
        let (_, upd) = m.apply(&mut eval, "lift", m.head(), &lift, None).unwrap();
        let (c1, ev1) = upd.unwrap();
        let base_obj = ev1.plate.parts[0].object.clone();
        let base_min_z = ev1.plate.parts[0].bounds().min[2];

        // 1. First Shift+D creates linked instance `bracket~1/body` ("body 2") preserving Z elevation.
        let b1 = duplicate_parts(&c1, &ev1, &[base_obj.clone()], false, true).unwrap();
        assert_eq!(b1.len(), 1);
        assert!(matches!(&b1[0], Change::Clone { instance, .. } if instance == "bracket"));
        let (_, upd) = m.apply(&mut eval, "dup-1", m.head(), &b1, None).unwrap();
        let (c2, ev2) = upd.unwrap();
        let p2 = plate_info(Some(&c2), &ev2, 2);
        assert_eq!(p2.parts.len(), 2);
        let inst1 = p2.parts.iter().find(|p| p.link == 1).expect("linked instance 1");
        assert_eq!(inst1.name, "body 2");
        assert_eq!(inst1.script, "bracket");
        assert!(
            !inst1.dropped && (inst1.origin[2] - 18.0).abs() < 0.25 && (inst1.min_mm[2] - base_min_z).abs() < 0.25,
            "Z preserved on linked instance: origin={:?} min_mm={:?} base_min_z={base_min_z}",
            inst1.origin,
            inst1.min_mm
        );

        // 2. Repeated Shift+D on the auto-selected clone creates "body 3" (never "body 2 3").
        let b2 = duplicate_parts(&c2, &ev2, &[inst1.object.clone()], false, true).unwrap();
        let (_, upd) = m.apply(&mut eval, "dup-2", m.head(), &b2, None).unwrap();
        let (c3, ev3) = upd.unwrap();
        let p3 = plate_info(Some(&c3), &ev3, 3);
        assert_eq!(p3.parts.len(), 3);
        let inst2 = p3.parts.iter().find(|p| p.link == 2).expect("linked instance 2");
        assert_eq!(inst2.name, "body 3");

        // 3. Multi-solid sketch: selecting ONLY one extruded solid duplicates only that solid as a
        // linked instance (`ClonePlaced`) without cloning unselected siblings.
        let sk_src = fab_model::sketch::Sketch {
            splines: vec![
                fab_model::sketch::Spline {
                    name: "spline1".into(),
                    points: vec![[20.0, 20.0], [40.0, 20.0], [40.0, 40.0], [20.0, 40.0]],
                    z: 0.0,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: None,
                    plane: None,
                    project: None,
                },
                fab_model::sketch::Spline {
                    name: "spline2".into(),
                    points: vec![[60.0, 20.0], [80.0, 20.0], [80.0, 40.0], [60.0, 40.0]],
                    z: 0.0,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: None,
                    plane: None,
                    project: None,
                },
            ],
            solids: vec![
                fab_model::sketch::Solid {
                    name: "extrude1".into(),
                    make: fab_model::sketch::Make::Extrude {
                        of: "spline1".into(),
                        height: 10.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
                fab_model::sketch::Solid {
                    name: "extrude2".into(),
                    make: fab_model::sketch::Make::Extrude {
                        of: "spline2".into(),
                        height: 15.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
            ],
            tail: Vec::new(),
        }
        .source();
        let add_sk = vec![Change::AddInstance {
            file: "sk1.cad.splash".into(),
            source: Some(sk_src),
            name: Some("sk1".into()),
            at: None,
        }];
        let (_, upd) = m.apply(&mut eval, "add-sketch", m.head(), &add_sk, None).unwrap();
        let (c4, ev4) = upd.unwrap();
        let ex1_obj = ev4.plate.placed_parts().find(|p| p.name == "extrude1").expect("extrude1 placed").object.clone();
        let ex2_obj = ev4.plate.placed_parts().find(|p| p.name == "extrude2").expect("extrude2 placed").object.clone();
        let b_sk = duplicate_parts(&c4, &ev4, &[ex1_obj], false, true).unwrap();
        assert_eq!(b_sk.len(), 1);
        assert!(matches!(&b_sk[0], Change::ClonePlaced { instance, object, .. } if instance == "sk1" && object == "extrude1"));
        let (_, upd) = m.apply(&mut eval, "dup-sketch-solid", m.head(), &b_sk, None).unwrap();
        let (c5, ev5) = upd.unwrap();
        let sk_clones: Vec<_> = ev5.plate.placed_parts().filter(|p| p.object.starts_with("sk1~")).collect();
        assert_eq!(sk_clones.len(), 1, "only the selected sketch solid was instanced: {:?}", sk_clones.iter().map(|p| &p.object).collect::<Vec<_>>());
        assert_eq!(sk_clones[0].object, "sk1~1/extrude1_done");
        assert_eq!(sk_clones[0].name, "extrude1 2");

        // 4. Atomic multi-select duplication of two different objects creates both in one undoable batch.
        let b_multi = duplicate_parts(&c5, &ev5, &[base_obj.clone(), ex2_obj], false, true).unwrap();
        assert_eq!(b_multi.len(), 2);
        let before_count = ev5.plate.parts.len();
        let (_, upd) = m.apply(&mut eval, "dup-multi", m.head(), &b_multi, None).unwrap();
        let (_, ev6) = upd.unwrap();
        assert_eq!(ev6.plate.parts.len(), before_count + 2);
        let (_, _, ev_undo) = m.history(&mut eval, m.head(), fab_model::HistoryAction::Undo, None).unwrap();
        assert_eq!(ev_undo.plate.parts.len(), before_count, "single Undo reverts entire multi-instance batch");
    }

    #[test]
    fn sketch_set_and_preview_on_wall_rim_converts_to_loft_without_snapping_back() {
        let mut m = FabModel::new("wall-rim-loft");
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let init_sk = fab_model::sketch::Sketch {
            splines: vec![
                fab_model::sketch::Spline {
                    name: "curve1".into(),
                    points: vec![[20.0, 20.0], [40.0, 35.0], [60.0, 20.0]],
                    z: 0.0,
                    smooth: true,
                    closed: false,
                    handles: Vec::new(),
                    shape: None,
                    plane: None,
                    project: None,
                },
                fab_model::sketch::Spline {
                    name: "rim1".into(),
                    points: Vec::new(),
                    z: 0.0,
                    smooth: true,
                    closed: false,
                    handles: Vec::new(),
                    shape: None,
                    plane: None,
                    project: None,
                },
            ],
            solids: vec![fab_model::sketch::Solid {
                name: "sheet1".into(),
                make: fab_model::sketch::Make::Wall {
                    of: "curve1".into(),
                    rim: "rim1".into(),
                    height: 20.0,
                    thickness: 2.0,
                    outward: true,
                    sheet: true,
                    taper: [1.0, 1.0],
                },
            }],
            tail: Vec::new(),
        };
        let init_changes = fab_model::sketch::changes("sk1", "sk1.cad.splash", true, false, &init_sk);
        let (_, upd) = m.apply(&mut eval, "init-sheet", m.head(), &init_changes, None).unwrap();
        let (c1, ev1) = upd.unwrap();

        // 1. Live drag preview on top rim converts Wall -> Loft in preview source with the moved vertex.
        let (_, before_sk, _) = sketch_of(&c1, "sk1").unwrap();
        let rim_before = before_sk.spline("rim1").unwrap().clone();
        assert!((rim_before.z - 20.0).abs() < 1e-6);
        let mut moved_rim = fab::api::SketchSpline {
            instance: "sk1".into(),
            name: "rim1".into(),
            z: rim_before.z,
            points: rim_before.points.clone(),
            smooth: rim_before.smooth,
            closed: rim_before.closed,
            handles: rim_before.handles.clone(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        moved_rim.points[1] = [42.0, 50.0];
        let live = fab::api::SketchLive {
            instance: "sk1".into(),
            splines: vec![moved_rim.clone()],
            remake: None,
        };
        let (_, preview_src) = sketch_preview(&c1, &live).expect("rim drag yields live loft preview");
        let preview_parsed = fab_model::sketch::Sketch::parse(&preview_src).expect("preview source parses");
        assert!(matches!(
            preview_parsed.solids[0].make,
            fab_model::sketch::Make::Loft { wall: Some(fab_model::sketch::LoftWall { sheet: true, .. }), .. }
        ));
        assert_eq!(preview_parsed.spline("rim1").unwrap().points[1], [42.0, 50.0]);

        // 2. Committing SketchSet on rim1 converts Wall -> Loft and keeps the moved vertex (no snap-back!).
        let action = PartAction::SketchSet { instance: "sk1".into(), splines: vec![moved_rim] };
        let ch = edits(&c1, &ev1, &action).unwrap();
        let (_, upd) = m.apply(&mut eval, "move-rim-vertex", m.head(), &ch, None).unwrap();
        let (c2, ev2) = upd.unwrap();
        let (_, after_sk, _) = sketch_of(&c2, "sk1").unwrap();
        assert_eq!(
            after_sk.solids[0].make,
            fab_model::sketch::Make::Loft {
                of: vec!["curve1".into(), "rim1".into()],
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: Some(fab_model::sketch::LoftWall { thickness: 2.0, outward: true, sheet: true }),
            }
        );
        assert_eq!(after_sk.spline("rim1").unwrap().points[1], [42.0, 50.0], "rim vertex must NOT snap back");
        assert_eq!(after_sk.spline("curve1").unwrap().points[1], [40.0, 35.0], "base spline stays unchanged");
        assert!(ev2.plate.excluded.iter().any(|x| x.part.name == "sheet1"), "lofted sheet stays non-printable");

        // 3. Single Undo cleanly restores the original Wall extrusion and original rim vertex.
        let (_, c_undo, ev_undo) = m.history(&mut eval, m.head(), fab_model::HistoryAction::Undo, None).unwrap();
        let (_, undone_sk, _) = sketch_of(&c_undo, "sk1").unwrap();
        assert!(matches!(undone_sk.solids[0].make, fab_model::sketch::Make::Wall { .. }));
        assert_eq!(undone_sk.spline("rim1").unwrap().points[1], [40.0, 35.0]);

        // 4. Editing the base spline alone keeps it a Wall extrusion and syncs rim1 to match.
        let mut moved_base = fab::api::SketchSpline {
            instance: "sk1".into(),
            name: "curve1".into(),
            z: 0.0,
            points: vec![[20.0, 20.0], [40.0, 44.0], [60.0, 20.0]],
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let base_ch = edits(&c_undo, &ev_undo, &PartAction::SketchSet { instance: "sk1".into(), splines: vec![moved_base.clone()] }).unwrap();
        let (_, upd) = m.apply(&mut eval, "move-base-vertex", m.head(), &base_ch, None).unwrap();
        let (c3, _) = upd.unwrap();
        let (_, base_sk, _) = sketch_of(&c3, "sk1").unwrap();
        assert!(matches!(base_sk.solids[0].make, fab_model::sketch::Make::Wall { .. }), "base spline edit stays Wall");
        moved_base.points[1] = [40.0, 44.0];
        assert_eq!(base_sk.spline("rim1").unwrap().points[1], moved_base.points[1], "rim follows base spline");
    }

    #[test]
    fn sketch_bridge_joins_same_sketch_splines_atomically() {
        let mut m = FabModel::new("bridge-join");
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let sk = fab_model::sketch::Sketch {
            splines: vec![
                fab_model::sketch::Spline {
                    name: "s1".into(),
                    points: vec![[10.0, 20.0], [30.0, 20.0]],
                    z: 0.0,
                    smooth: false,
                    closed: false,
                    handles: Vec::new(),
                    shape: None,
                    plane: None,
                    project: None,
                },
                fab_model::sketch::Spline {
                    name: "s2".into(),
                    points: vec![[50.0, 20.0], [70.0, 20.0]],
                    z: 0.0,
                    smooth: false,
                    closed: false,
                    handles: Vec::new(),
                    shape: None,
                    plane: None,
                    project: None,
                },
            ],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let (_, upd) = m.apply(
            &mut eval,
            "add-sk",
            m.head(),
            &fab_model::sketch::changes("sk1", "sk1.cad.splash", true, false, &sk),
            None,
        ).unwrap();
        let (c1, ev1) = upd.unwrap();
        let joined = fab::api::SketchSpline {
            instance: "sk1".into(),
            name: "s1".into(),
            z: 0.0,
            points: vec![[10.0, 20.0], [30.0, 20.0], [35.0, 20.0], [40.0, 20.0], [45.0, 20.0], [50.0, 20.0], [70.0, 20.0]],
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let ch = edits(
            &c1,
            &ev1,
            &PartAction::SketchBridge {
                primary: joined.clone(),
                remove: Some(("sk1".into(), "s2".into())),
            },
        ).expect("SketchBridge edits");
        let (_, upd) = m.apply(&mut eval, "bridge-join", m.head(), &ch, None).unwrap();
        let (c2, _) = upd.unwrap();
        let (_, after, _) = sketch_of(&c2, "sk1").unwrap();
        assert_eq!(after.splines.len(), 1, "second spline must be deleted and first kept");
        assert_eq!(after.splines[0].name, "s1");
        assert_eq!(after.splines[0].points.len(), 7, "joined bridge points must be preserved, not overwritten");
        assert!(after.spline("s2").is_none(), "s2 must be removed atomically");
    }

    #[test]
    fn apply_plate_and_print_settings_are_atomic_and_undoable() {
        let (mut m, mut eval, c0, ev0) = model(
            "let body = m.box({size: [20mm 12mm 20mm]})\nlet lid = m.box({size: [20mm 4mm 20mm] at: [30mm 0 0]})\nobject(body)\nobject(lid)\n",
        );

        // 1. ApplyPlateSettings sets new global settings in one undoable batch.
        let ch1 = edits(
            &c0,
            &ev0,
            &PartAction::ApplyPlateSettings {
                settings: vec![
                    ("layer_height".into(), "0.12".into()),
                    ("wall_loops".into(), "4".into()),
                    ("sparse_infill_density".into(), "35%".into()),
                ],
            },
        )
        .unwrap();
        let (_, upd1) = m.apply(&mut eval, "preset-global", m.head(), &ch1, None).unwrap();
        let (c1, ev1) = upd1.unwrap();
        assert!(ev1.plate.settings.contains(&("layer_height".into(), "0.12".into())));
        assert!(ev1.plate.settings.contains(&("wall_loops".into(), "4".into())));
        assert!(ev1.plate.settings.contains(&("sparse_infill_density".into(), "35%".into())));

        // 2. A second ApplyPlateSettings replaces previous overrides and resets stale keys atomically.
        let ch2 = edits(
            &c1,
            &ev1,
            &PartAction::ApplyPlateSettings {
                settings: vec![
                    ("layer_height".into(), "0.28".into()),
                    ("sparse_infill_pattern".into(), "zig-zag".into()),
                ],
            },
        )
        .unwrap();
        let (_, upd2) = m.apply(&mut eval, "preset-draft", m.head(), &ch2, None).unwrap();
        let (c2, ev2) = upd2.unwrap();
        assert!(ev2.plate.settings.contains(&("layer_height".into(), "0.28".into())));
        assert!(ev2.plate.settings.contains(&("sparse_infill_pattern".into(), "zig-zag".into())));
        assert!(!ev2.plate.settings.iter().any(|(k, _)| k == "wall_loops"), "stale global wall_loops reset");
        assert!(!ev2.plate.settings.iter().any(|(k, _)| k == "sparse_infill_density"), "stale global density reset");

        // 3. ApplyPrintSettings applies to multiple parts atomically and strips plate-only keys.
        let ch3 = edits(
            &c2,
            &ev2,
            &PartAction::ApplyPrintSettings {
                objects: vec!["bracket/body".into(), "bracket/lid".into()],
                settings: vec![
                    ("wall_loops".into(), "5".into()),
                    ("sparse_infill_density".into(), "60%".into()),
                    ("enable_prime_tower".into(), "1".into()),
                ],
            },
        )
        .unwrap();
        let (_, upd3) = m.apply(&mut eval, "paste-parts", m.head(), &ch3, None).unwrap();
        let (_, ev3) = upd3.unwrap();
        for obj in ["bracket/body", "bracket/lid"] {
            let p = ev3.plate.placed_parts().find(|p| p.object == obj).expect("part exists");
            assert!(p.print.contains(&("wall_loops".into(), "5".into())), "{obj} wall_loops: {:?}", p.print);
            assert!(p.print.contains(&("sparse_infill_density".into(), "60%".into())), "{obj} density: {:?}", p.print);
            assert!(!p.print.iter().any(|(k, _)| k == "enable_prime_tower"), "{obj} ignores plate-only key");
        }

        // 4. Single Undo reverts both objects' pasted settings together.
        let (_, _, ev_undo) = m.history(&mut eval, m.head(), fab_model::HistoryAction::Undo, None).unwrap();
        for obj in ["bracket/body", "bracket/lid"] {
            let p = ev_undo.plate.placed_parts().find(|p| p.object == obj).expect("part exists");
            assert!(!p.print.iter().any(|(k, _)| k == "wall_loops"), "{obj} reverted wall_loops");
            assert!(!p.print.iter().any(|(k, _)| k == "sparse_infill_density"), "{obj} reverted density");
        }
    }
}
