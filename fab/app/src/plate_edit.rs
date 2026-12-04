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
pub fn moves(ev: &Evaluated, action: &PartAction) -> Option<Vec<PartMove>> {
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
        PartAction::Tilt { object, axis, deg } => {
            let i = part(object)?;
            if ev.placed_handles(i).is_some_and(|h| !h.drop) {
                return None;
            }
            let c = ev.plate.placed_part(i)?.bounds().center();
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
    if let Some(out) = sketch_edits(c, action) {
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
        PartAction::Tilt { object, axis, deg } => {
            let Some(i) = ev.plate.placed_parts().position(|p| p.object == *object) else { return Ok(Vec::new()) };
            let (Some(o), Some(part)) = (origin(ev, i), ev.plate.placed_part(i)) else { return Ok(Vec::new()) };
            let c = part.bounds().center();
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
        PartAction::ClearPlateSettings => vec![Change::PlateSettings { set: Vec::new(), reset: ev.plate.settings.iter().map(|(k, _)| k.clone()).collect() }],
        PartAction::SetArrangeGap(gap) => vec![Change::ArrangeGap(Some(*gap))],
        // Every object back to its slot in the plate's arrangement.
        PartAction::Arrange => {
            let mut out = Vec::new();
            for i in &c.instances {
                for o in &i.script.objects {
                    out.push(Change::Place { instance: i.name.clone(), object: o.name.clone(), arg: PlaceArg::At(None) });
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
        // A demo object's script (once in the project, however it was edited), placed in a free spot.
        PartAction::Add { shape } if crate::demo_part::ADDABLE.iter().any(|(id, ..)| id == shape) => {
            let (_, file, source, size) = crate::demo_part::ADDABLE.iter().find(|(id, ..)| id == shape).unwrap();
            let source = (!c.instances.iter().any(|i| i.script.file == *file)).then(|| source.to_string());
            vec![Change::AddInstance { file: file.to_string(), source, name: None, at: Some(new_object_at(ev, shape, *size)?) }]
        }
        // A new object script of one primitive, placed in a free spot.
        PartAction::Add { shape } => {
            let taken = |n: &str| c.instance(n).is_some() || c.instances.iter().any(|i| i.script.file == script_file(n));
            let name = (1..).map(|i| format!("{shape}{i}")).find(|n| !taken(n)).unwrap();
            let code = fab_model::program::add_preset(shape);
            let source = format!("{}let {name} = {code}\nobject({name})\n", fab_model::program::EMPTY);
            let at = new_object_at(ev, &name, [30.0, 30.0])?;
            vec![Change::AddInstance { file: script_file(&name), source: Some(source), name: Some(name), at: Some(at) }]
        }
        PartAction::SeamBevel { instance, value, chamfer } => {
            return crate::merge::seam_bevel_edits(c, instance, *value, *chamfer);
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
            set.shape.map(|s| s.to_text()),
            set.plane.map(to_model_plane),
            set.project.as_ref().map(to_model_project),
        );
    }
    if let Some((name, make)) = &live.remake {
        sketch.solids.iter_mut().find(|s| s.name == *name)?.make = to_make(make);
    }
    let warp = fab_model::sketch::SketchWarp::between(&old, &sketch);
    if warp.is_active() {
        warp.remap_tail(&mut sketch.tail);
    }
    Some((file, sketch.source()))
}

/// The edits of the sketch tool's actions (a spline added, splines set or taken out, a solid made
/// of them), each one batch; None for any other action. Preserves all paint/support statements in
/// the sketch script and atomically warps brush strokes & flood seeds when solid geometry changes.
fn sketch_edits(c: &Compiled, action: &PartAction) -> Option<Result<Vec<Change>, String>> {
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
                shape: section.shape.map(|s| s.to_text()),
                plane: section.plane.map(to_model_plane),
                project: None,
            });
            Ok(changes_preserving_paint(&c.strokes, instance, &file, new, renew, None, &sketch))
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
                    set.shape.map(|s| s.to_text()),
                    set.plane.map(to_model_plane),
                    set.project.as_ref().map(to_model_project),
                );
            }
            if let PartAction::SketchMove { remake: Some((name, make)), .. } = action {
                if let Some(s) = sketch.solids.iter_mut().find(|s| s.name == *name) {
                    s.make = to_make(make);
                }
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchDelete { instance, splines } => {
            let Some((file, sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let next = sketch.without(splines);
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&sketch), &next))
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
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchUnproject { instance, splines } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            for name in splines {
                let Some(s) = sketch.splines.iter_mut().find(|s| s.name == *name) else { return Some(gone()) };
                s.project = None;
            }
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchMake { instance, make } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            if let Err(why) = push_sketch_make(&mut sketch, make) {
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
            Ok(changes_preserving_paint(&c.strokes, instance, &file, new, renew, old.as_ref(), &sketch))
        }
        PartAction::SketchRemake { instance, name, make } => {
            let Some((file, mut sketch, renew)) = sketch_of(c, instance) else { return Some(gone()) };
            let old = sketch.clone();
            let make = to_make(make);
            if let Err(why) = sketch.check(&make) {
                return Some(Err(why));
            }
            let Some(solid) = sketch.solids.iter_mut().find(|s| s.name == *name) else { return Some(gone()) };
            solid.make = make;
            Ok(changes_preserving_paint(&c.strokes, instance, &file, false, renew, Some(&old), &sketch))
        }
        PartAction::SketchExtrudeToLoft { instance, name } => {
            match extrude_to_loft_edits(c, instance, name) {
                Ok((edits, _)) => Ok(edits),
                Err(why) => Err(why),
            }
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

/// Predict the `(instance, solid_name)` pair(s) that a `SketchMake` or `SketchMakeMany` action
/// will emit so the app can select the newly created 3D solid(s) once the edit commits.
pub fn sketch_make_created(c: &Compiled, action: &PartAction) -> Vec<(String, String)> {
    match action {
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
        _ => Vec::new(),
    }
}

fn push_sketch_make(sketch: &mut fab_model::sketch::Sketch, make: &fab::api::SketchMake) -> Result<String, String> {
    use fab::api::SketchMake;
    use fab_model::sketch::{Solid, Spline};
    let stem = match make {
        SketchMake::Loft { .. } => "loft",
        SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. } => "extrude",
        SketchMake::Lathe(_) => "lathe",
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
        S::Loft { of, top, bottom, top_chamfer, bottom_chamfer } => Make::Loft {
            of: of.clone(), top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer,
        },
        S::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => Make::Extrude {
            of: of.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        S::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => Make::ExtrudeRegion {
            z: *z, outer: outer.clone(), holes: holes.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        S::Lathe(s) => Make::Lathe(s.clone()),
        S::Sweep { profile, path } => Make::Sweep { profile: profile.clone(), path: path.clone() },
        S::Wall { of, rim, height, thickness, outward, sheet, taper } => Make::Wall { of: of.clone(), rim: rim.clone(), height: *height, thickness: *thickness, outward: *outward, sheet: *sheet, taper: *taper },
    }
}

/// The shell's view of a solid's making.
fn from_make(make: &fab_model::sketch::Make) -> fab::api::SketchMake {
    use fab::api::SketchMake as S;
    use fab_model::sketch::Make;
    match make {
        Make::Loft { of, top, bottom, top_chamfer, bottom_chamfer } => S::Loft {
            of: of.clone(), top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer,
        },
        Make::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => S::Extrude {
            of: of.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        Make::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => S::ExtrudeRegion {
            z: *z, outer: outer.clone(), holes: holes.clone(), height: *height, top: *top, bottom: *bottom,
            top_chamfer: *top_chamfer, bottom_chamfer: *bottom_chamfer, taper: *taper, twist: *twist,
        },
        Make::Lathe(s) => S::Lathe(s.clone()),
        Make::Sweep { profile, path } => S::Sweep { profile: profile.clone(), path: path.clone() },
        Make::Wall { of, rim, height, thickness, outward, sheet, taper } => S::Wall { of: of.clone(), rim: rim.clone(), height: *height, thickness: *thickness, outward: *outward, sheet: *sheet, taper: *taper },
    }
}

/// The name of object `id` (`instance/object`), which its bodies are named by: its placement's
/// own, else the object's.
fn object_name(instance: Option<&fab_model::program::Instance>, id: &str) -> String {
    let object = split_id(id).map_or(id, |(_, o)| o);
    instance.and_then(|i| i.placed.iter().find(|p| p.object == object)).and_then(|p| p.name.clone()).unwrap_or_else(|| object.to_string())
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
                model_from_printer: ev.placed_frame(i).and_then(crate::paint_edit::inverse).unwrap_or([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]),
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
            }
        })
        .collect();
    let bed = &ev.machine.bed;
    let sketches = c.into_iter().flat_map(|c| &c.instances).filter(|i| i.link == 0).flat_map(|i| {
        fab_model::sketch::Sketch::parse(i.script.source()).into_iter().flat_map(|s| s.splines).map(|s| fab::api::SketchSpline {
            instance: i.name.clone(), name: s.name, points: s.points, z: s.z, smooth: s.smooth, closed: s.closed, handles: s.handles,
            shape: s.shape.as_deref().and_then(fab::api::SketchShape::from_text),
            plane: s.plane.map(from_model_plane),
            project: s.project.map(from_model_project),
        })
    }).collect();
    let sketch_solids = c.into_iter().flat_map(|c| &c.instances).filter(|i| i.link == 0).flat_map(|i| {
        fab_model::sketch::Sketch::parse(i.script.source()).into_iter().flat_map(|s| s.solids).map(|s| (i.name.clone(), s.name, from_make(&s.make)))
    }).collect();
    let merged_seams = crate::merge::merged_seams(c, ev);
    PlateInfo {
        parts,
        sketches,
        sketch_solids,
        merged_seams,
        arrange_gap: ev.arrange_gap,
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
            let d = moves(&ev, &action).unwrap()[0].delta;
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
            let moves = moves(&ev, &PartAction::Place { object: part.object.clone(), at, z: None, rotate: 90.0 }).unwrap();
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
        assert!(moves(&ev, &move_z).is_none(), "3D Z placement goes through edits to preserve drop: false");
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
        let tilt = PartAction::Tilt { object: shifted.object.clone(), axis: 0, deg: 45.0 };
        assert!(moves(&ev, &tilt).is_none(), "un-dropped tilt goes through edits");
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
                    taper: 1.0,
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
        let _ = SketchMake::Loft { of: Vec::new(), top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false };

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
                        taper: 1.0,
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
                        taper: 1.0,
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
                taper: 1.0,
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
                    taper: 1.0,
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
}
