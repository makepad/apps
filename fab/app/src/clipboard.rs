//! Self-contained clipboard for 2D shapes, 2D splines, sketch-backed 3D solids,
//! and regular 3D models (primitives, scripted parts, multi-object assemblies,
//! linked clones, and imported meshes).
//!
//! Snapshots hold full spline/solid/script data rather than references so that:
//! - Cut + Paste is lossless even after the source spline, solid, or script is deleted.
//! - Pasting across plates works even when the target plate lacks the source script or colours.
//! - Sketch solids paste independently without duplicating sibling solids in the same sketch.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use fab::api::{SketchShape, SketchSpline, SketchText};
use fab_model::eval::{free_spot, spot_reached, Evaluated};
use fab_model::program::{color_srgb, part_id, split_link, Compiled, Instance};
use fab_model::project::{self, ColorDef};
use fab_model::sketch::{self, Make, Sketch, Solid, Spline};
use fab_model::{script_file, Change, PlaceArg};

use crate::plate_edit;

/// Self-contained snapshot captured by Cut or Copy.
#[derive(Clone, Debug)]
pub struct Clipboard {
    sketches: Vec<ClipSketch>,
    models: Vec<ClipModel>,
    /// Print colours referenced by captured solids/models (for cross-plate paste).
    colors: Vec<ColorDef>,
    /// True when created by Cut: the first Paste restores in place (zero offset).
    from_cut: bool,
    /// Number of pastes performed since this clipboard entry was captured.
    paste_count: u32,
}

#[derive(Clone, Debug)]
struct ClipSketch {
    source_instance: String,
    splines: Vec<ClipSpline>,
    solids: Vec<ClipSketchSolid>,
}

#[derive(Clone, Debug)]
struct ClipSpline {
    spline: Spline,
    /// True when the user explicitly selected this 2D shape/spline (rather than pulling it in
    /// solely as an input to a selected 3D sketch solid).
    standalone: bool,
}

#[derive(Clone, Debug)]
struct ClipSketchSolid {
    solid: Solid,
    display_name: Option<String>,
    color: Option<String>,
    paint: Vec<(u32, String)>,
    print: bool,
    hidden: bool,
    settings: Vec<(String, String)>,
    bounds: Option<([f64; 3], [f64; 3])>,
}

#[derive(Clone, Debug)]
struct ClipModel {
    source_instance: String,
    stem: String,
    source: String,
    params: Vec<(String, f64)>,
    objects: Vec<ClipObject>,
}

#[derive(Clone, Debug)]
struct ClipObject {
    object: String,
    /// True when this emitted object should appear on the plate in the pasted copy.
    include: bool,
    display_name: Option<String>,
    at: Option<[f64; 2]>,
    z: f64,
    rotate: [f64; 3],
    scale: [f64; 3],
    drop: bool,
    color: Option<String>,
    paint: Vec<(u32, String)>,
    print: bool,
    hidden: bool,
    settings: Vec<(String, String)>,
    eval_origin: Option<[f64; 3]>,
    bounds: Option<([f64; 3], [f64; 3])>,
}

/// Planned atomic paste batch plus post-paste selection targets.
#[derive(Clone, Debug)]
pub struct PastePlan {
    pub changes: Vec<Change>,
    /// Standalone 2D shapes/splines pasted (`(instance, spline_name)`).
    pub select_splines: Vec<(String, String)>,
    /// 3D objects pasted (`(instance, emitted_object_name)`), resolved to part IDs after build.
    pub select_objects: Vec<(String, String)>,
    pub summary: String,
}

fn round_mm(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Bake live `ScriptRef::params` overrides (metres) for `Make::Extrude` solids into `sketch`
/// so serialising `sketch` never drops parameter-panel height/bevel edits.
fn apply_extrude_params(sketch: &mut Sketch, params: &[(String, f64)]) {
    if params.is_empty() {
        return;
    }
    let param = |key: &str| params.iter().find(|(k, _)| k == key).map(|(_, v)| *v * 1000.0);
    for solid in &mut sketch.solids {
        match &mut solid.make {
            Make::Extrude { height, top, bottom, top_chamfer, bottom_chamfer, .. }
            | Make::ExtrudeRegion { height, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                if let Some(h) = param(&format!("{}_height", solid.name)) {
                    if h.is_finite() && h > 0.0 {
                        *height = round_mm(h);
                    }
                }
                if let Some(tv) = param(&format!("{}_top", solid.name)) {
                    if tv.is_finite() {
                        *top = round_mm(tv.abs());
                        if tv < 0.0 { *top_chamfer = true; } else if tv > 0.0 { *top_chamfer = false; }
                    }
                }
                if let Some(bv) = param(&format!("{}_bottom", solid.name)) {
                    if bv.is_finite() {
                        *bottom = round_mm(bv.abs());
                        if bv < 0.0 { *bottom_chamfer = true; } else if bv > 0.0 { *bottom_chamfer = false; }
                    }
                }
            }
            Make::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                if let Some(tv) = param(&format!("{}_top", solid.name)) {
                    if tv.is_finite() {
                        *top = round_mm(tv.abs());
                        if tv < 0.0 { *top_chamfer = true; } else if tv > 0.0 { *top_chamfer = false; }
                    }
                }
                if let Some(bv) = param(&format!("{}_bottom", solid.name)) {
                    if bv.is_finite() {
                        *bottom = round_mm(bv.abs());
                        if bv < 0.0 { *bottom_chamfer = true; } else if bv > 0.0 { *bottom_chamfer = false; }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Non-rim input splines that define `make`.
fn input_splines(make: &Make) -> Vec<&str> {
    match make {
        Make::Loft { of, .. } => of.iter().map(String::as_str).collect(),
        Make::Extrude { of, .. } | Make::Lathe { of, .. } | Make::Wall { of, .. } => vec![of.as_str()],
        Make::ExtrudeRegion { .. } => Vec::new(),
        Make::Sweep { profile, path, .. } => vec![profile.as_str(), path.as_str()],
    }
}

fn solid_stem(make: &Make) -> &'static str {
    match make {
        Make::Loft { wall: Some(w), .. } => if w.sheet { "sheet" } else { "wall" },
        Make::Loft { .. } => "loft",
        Make::Extrude { .. } | Make::ExtrudeRegion { .. } => "extrude",
        Make::Lathe { .. } => "lathe",
        Make::Sweep { .. } => "sweep",
        Make::Wall { sheet: true, .. } => "sheet",
        Make::Wall { .. } => "wall",
    }
}

/// Shift a spline's control points AND parametric shape center in plate XY by `delta` (mm).
/// For splines on an off-axis 3D workplane, shifts `plane.origin` in plate XY instead.
fn shift_spline(mut s: Spline, delta: [f64; 2]) -> Spline {
    if delta[0].abs() < 1e-9 && delta[1].abs() < 1e-9 {
        return s;
    }
    if let Some(pl) = &mut s.plane {
        pl.origin[0] = round_mm(pl.origin[0] + delta[0]);
        pl.origin[1] = round_mm(pl.origin[1] + delta[1]);
        return s;
    }
    for p in &mut s.points {
        p[0] = round_mm(p[0] + delta[0]);
        p[1] = round_mm(p[1] + delta[1]);
    }
    if let Some(text) = &s.shape {
        if let Some(mut sh) = SketchShape::from_text(text) {
            sh.center[0] = round_mm(sh.center[0] + delta[0]);
            sh.center[1] = round_mm(sh.center[1] + delta[1]);
            s.shape = Some(sh.to_text());
        } else if let Some(mut st) = SketchText::from_text(text) {
            st.center[0] = round_mm(st.center[0] + delta[0]);
            st.center[1] = round_mm(st.center[1] + delta[1]);
            s.shape = Some(st.to_text());
        }
    }
    s
}

/// Evaluated world-space origin and unioned AABB of all placed bodies belonging to `inst` / `object`.
fn evaluated_object_geometry(
    inst: &Instance,
    object: &str,
    ev: &Evaluated,
) -> (Option<[f64; 3]>, Option<([f64; 3], [f64; 3])>) {
    let mut origin = None;
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    let mut any = false;
    for placed in inst.placed.iter().filter(|p| p.object == object) {
        let Some(solid) = inst.script.program.solids.get(placed.solid) else { continue };
        let pid = part_id(&inst.name, &solid.id);
        let Some(i) = ev.plate.placed_parts().position(|p| p.object == pid) else { continue };
        if origin.is_none() {
            origin = ev.placed_frame(i).map(|f| [f[0][3], f[1][3], f[2][3]]);
        }
        if let Some(part) = ev.plate.placed_part(i) {
            let b = part.bounds();
            for k in 0..3 {
                lo[k] = lo[k].min(b.min[k]);
                hi[k] = hi[k].max(b.max[k]);
            }
            any = true;
        }
    }
    (origin, any.then_some((lo, hi)))
}

fn record_color(ev: &Evaluated, colors: &mut Vec<ColorDef>, seen: &mut HashSet<String>, name: &str) {
    if !name.is_empty() && seen.insert(name.to_string()) {
        colors.push(plate_edit::color_def(ev, name));
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

fn describe_counts(verb: &str, shapes: usize, splines: usize, solids: usize) -> String {
    let total_2d = shapes + splines;
    match (total_2d > 0, solids > 0) {
        (true, true) => format!("{verb} {}", plural(total_2d + solids, "item", "items")),
        (false, true) => format!("{verb} {}", plural(solids, "model", "models")),
        (true, false) => {
            if splines == 0 {
                format!("{verb} {}", plural(shapes, "shape", "shapes"))
            } else if shapes == 0 {
                format!("{verb} {}", plural(splines, "spline", "splines"))
            } else {
                format!("{verb} {}", plural(total_2d, "shape", "shapes"))
            }
        }
        (false, false) => format!("{verb} nothing"),
    }
}

/// Resolve emitted `(instance, object)` pairs to concrete placed part IDs (`instance/solid`)
/// against a freshly compiled `Compiled` state.
pub fn resolve_part_ids(c: &Compiled, objects: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (instance, object) in objects {
        let Some(inst) = c.instance(instance) else { continue };
        for placed in inst.placed.iter().filter(|p| p.object == *object) {
            if let Some(solid) = inst.script.program.solids.get(placed.solid) {
                let id = part_id(&inst.name, &solid.id);
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
    }
    out
}

/// Capture the current 2D sketch selection and/or 3D part selection into a self-contained
/// [`Clipboard`], and when `cut` is true also produce the single atomic delete batch.
pub fn capture(
    c: &Compiled,
    ev: &Evaluated,
    selected_splines: &[SketchSpline],
    selected_parts: &[String],
    cut: bool,
) -> Result<(Clipboard, Vec<Change>, String), String> {
    // 1. Group explicitly selected 2D splines by sketch instance.
    let mut sel_splines_by_inst: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for sp in selected_splines {
        let list = sel_splines_by_inst.entry(sp.instance.clone()).or_default();
        if !list.contains(&sp.name) {
            list.push(sp.name.clone());
        }
    }

    // 2. Partition selected 3D parts into sketch solids vs regular 3D models.
    let mut sel_sketch_solids: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut sel_regular: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut regular_part_ids: Vec<String> = Vec::new();
    for id in selected_parts {
        let Some((inst, emitted)) = c.object(id) else { continue };
        if plate_edit::sketch_of(c, &inst.name).is_some() {
            sel_sketch_solids.entry(inst.name.clone()).or_default().insert(emitted.name.clone());
        } else {
            sel_regular.entry(inst.name.clone()).or_default().insert(emitted.name.clone());
            regular_part_ids.push(id.clone());
        }
    }

    if sel_splines_by_inst.is_empty() && sel_sketch_solids.is_empty() && sel_regular.is_empty() {
        return Err("Select a shape, spline or 3D model first.".into());
    }

    let mut sketches = Vec::new();
    let mut models = Vec::new();
    let mut colors = Vec::new();
    let mut seen_colors = HashSet::new();
    let mut cut_changes = Vec::new();

    let mut count_shapes = 0usize;
    let mut count_splines = 0usize;
    let mut count_solids = 0usize;

    // 3. Process every involved sketch instance.
    let sketch_instances: BTreeSet<String> = sel_splines_by_inst
        .keys()
        .chain(sel_sketch_solids.keys())
        .cloned()
        .collect();

    for inst_name in sketch_instances {
        let Some(inst) = c.instance(&inst_name) else { continue };
        let Some((file, mut sketch, renew)) = plate_edit::sketch_of(c, &inst_name) else { continue };
        apply_extrude_params(&mut sketch, &inst.params);

        let explicit_splines: Vec<String> = sel_splines_by_inst.get(&inst_name).cloned().unwrap_or_default();
        let explicit_spline_set: HashSet<&str> = explicit_splines.iter().map(String::as_str).collect();
        let explicit_solids: BTreeSet<String> = sel_sketch_solids.get(&inst_name).cloned().unwrap_or_default();

        // Solids to capture: explicitly selected solids, plus on Cut any solid whose non-rim
        // inputs are all being cut (so Cut + Paste of an extruded shape's base spline is lossless).
        let mut captured_solid_names: BTreeSet<String> = explicit_solids.clone();
        if cut && !explicit_spline_set.is_empty() {
            for solid in &sketch.solids {
                let inputs = input_splines(&solid.make);
                if !inputs.is_empty() && inputs.iter().all(|n| explicit_spline_set.contains(n)) {
                    captured_solid_names.insert(solid.name.clone());
                }
            }
        }

        // Collect all non-rim splines needed by captured solids.
        let mut solid_input_set: HashSet<String> = HashSet::new();
        for solid in &sketch.solids {
            if captured_solid_names.contains(&solid.name) {
                for n in input_splines(&solid.make) {
                    solid_input_set.insert(n.to_string());
                }
            }
        }

        // Build captured splines in sketch order (preserving original order for Lofts etc.).
        let mut clip_splines = Vec::new();
        for sp in &sketch.splines {
            let is_explicit = explicit_spline_set.contains(sp.name.as_str());
            let is_solid_input = solid_input_set.contains(&sp.name);
            if !is_explicit && !is_solid_input {
                continue;
            }
            // A spline explicitly selected without a captured solid depending on it stays standalone
            // so Paste re-selects it as a 2D shape/spline.
            let standalone = is_explicit && !is_solid_input;
            if standalone {
                if sp.shape.is_some() { count_shapes += 1; } else { count_splines += 1; }
            }
            clip_splines.push(ClipSpline { spline: sp.clone(), standalone });
        }

        // Build captured sketch solids with their placement overrides (colour, paint, settings...).
        let mut clip_solids = Vec::new();
        for solid in &sketch.solids {
            if !captured_solid_names.contains(&solid.name) {
                continue;
            }
            let placed = inst.placed.iter().find(|p| p.object == solid.name);
            let color = placed.and_then(|p| p.color.clone());
            let paint: Vec<(u32, String)> = placed
                .map(|p| p.paint.iter().map(|(rgb, n)| (color_srgb(*rgb), n.clone())).collect())
                .unwrap_or_default();
            if let Some(cn) = &color {
                record_color(ev, &mut colors, &mut seen_colors, cn);
            }
            for (_, cn) in &paint {
                record_color(ev, &mut colors, &mut seen_colors, cn);
            }
            let (_, bounds) = evaluated_object_geometry(inst, &solid.name, ev);
            clip_solids.push(ClipSketchSolid {
                solid: solid.clone(),
                display_name: placed.and_then(|p| p.name.clone()),
                color,
                paint,
                print: placed.is_none_or(|p| p.print),
                hidden: placed.is_some_and(|p| p.hidden),
                settings: placed.map(|p| p.settings.clone()).unwrap_or_default(),
                bounds,
            });
            count_solids += 1;
        }

        if !clip_splines.is_empty() || !clip_solids.is_empty() {
            sketches.push(ClipSketch {
                source_instance: inst_name.clone(),
                splines: clip_splines,
                solids: clip_solids,
            });
        }

        if cut {
            // Remove explicitly selected solids AND any solid that references an explicitly cut spline.
            let mut removed_solid_names: HashSet<&str> = captured_solid_names.iter().map(String::as_str).collect();
            for solid in &sketch.solids {
                if solid.make.splines().iter().any(|n| explicit_spline_set.contains(n)) {
                    removed_solid_names.insert(solid.name.as_str());
                }
            }
            let kept_solids: Vec<Solid> = sketch
                .solids
                .iter()
                .filter(|s| !removed_solid_names.contains(s.name.as_str()))
                .cloned()
                .collect();
            let kept_needed_splines: HashSet<&str> = kept_solids
                .iter()
                .flat_map(|s| s.make.splines())
                .collect();
            let removed_solid_splines: HashSet<&str> = sketch
                .solids
                .iter()
                .filter(|s| captured_solid_names.contains(&s.name))
                .flat_map(|s| s.make.splines())
                .chain(
                    sketch
                        .solids
                        .iter()
                        .filter(|s| removed_solid_names.contains(s.name.as_str()))
                        .filter_map(|s| match &s.make {
                            Make::Wall { rim, .. } => Some(rim.as_str()),
                            _ => None,
                        }),
                )
                .collect();
            let kept_splines: Vec<Spline> = sketch
                .splines
                .iter()
                .filter(|s| {
                    let name = s.name.as_str();
                    !explicit_spline_set.contains(name)
                        && (!removed_solid_splines.contains(name) || kept_needed_splines.contains(name))
                })
                .cloned()
                .collect();
            let tail = sketch.filtered_tail(&kept_solids);
            let after = Sketch { splines: kept_splines, solids: kept_solids, tail };
            if after.splines.is_empty() && after.solids.is_empty() {
                cut_changes.push(Change::RemoveInstance { instance: inst_name });
            } else {
                cut_changes.extend(sketch::changes(&inst_name, &file, false, renew, &after));
            }
        }
    }

    // 4. Process every involved regular 3D model instance.
    for (inst_name, selected_objs) in &sel_regular {
        let Some(inst) = c.instance(inst_name) else { continue };
        let mut objects = Vec::new();
        for emitted in &inst.script.objects {
            let placed = inst.placed.iter().find(|p| p.object == emitted.name);
            let show = placed.is_some_and(|p| p.show);
            let include = show && selected_objs.contains(&emitted.name);
            let color = placed.and_then(|p| p.color.clone());
            let paint: Vec<(u32, String)> = placed
                .map(|p| p.paint.iter().map(|(rgb, n)| (color_srgb(*rgb), n.clone())).collect())
                .unwrap_or_default();
            if include {
                if let Some(cn) = &color {
                    record_color(ev, &mut colors, &mut seen_colors, cn);
                }
                for (_, cn) in &paint {
                    record_color(ev, &mut colors, &mut seen_colors, cn);
                }
                count_solids += 1;
            }
            let (eval_origin, bounds) = if include {
                evaluated_object_geometry(inst, &emitted.name, ev)
            } else {
                (None, None)
            };
            objects.push(ClipObject {
                object: emitted.name.clone(),
                include,
                display_name: placed.and_then(|p| p.name.clone()),
                at: placed.and_then(|p| p.at),
                z: placed.map_or(0.0, |p| p.z),
                rotate: placed.map_or([0.0; 3], |p| p.rotate),
                scale: placed.map_or([1.0; 3], |p| p.scale),
                drop: placed.is_none_or(|p| p.drop),
                color,
                paint,
                print: placed.is_none_or(|p| p.print),
                hidden: placed.is_some_and(|p| p.hidden),
                settings: placed.map(|p| p.settings.clone()).unwrap_or_default(),
                eval_origin,
                bounds,
            });
        }
        if objects.iter().any(|o| o.include) {
            models.push(ClipModel {
                source_instance: inst.name.clone(),
                stem: project::stem(&inst.script.file).to_string(),
                source: inst.script.source().to_string(),
                params: inst.params.clone(),
                objects,
            });
        }
    }

    if sketches.is_empty() && models.is_empty() {
        return Err("Nothing selectable was found in the current model.".into());
    }

    if cut && !regular_part_ids.is_empty() {
        cut_changes.extend(plate_edit::delete_edits(c, &regular_part_ids, false)?);
    }

    let summary = describe_counts(if cut { "Cut" } else { "Copied" }, count_shapes, count_splines, count_solids);
    let clip = Clipboard { sketches, models, colors, from_cut: cut, paste_count: 0 };
    Ok((clip, cut_changes, summary))
}

impl Clipboard {
    /// Combined XY footprint (`(min, max)`) and maximum height of everything on the clipboard.
    fn footprint(&self) -> Option<([f64; 2], [f64; 2], f64)> {
        let mut lo = [f64::MAX; 2];
        let mut hi = [f64::MIN; 2];
        let mut max_h = 0.0f64;
        let mut any = false;
        let mut include_xy = |x: f64, y: f64| {
            lo[0] = lo[0].min(x);
            lo[1] = lo[1].min(y);
            hi[0] = hi[0].max(x);
            hi[1] = hi[1].max(y);
            any = true;
        };
        for sk in &self.sketches {
            for sp in &sk.splines {
                for p in &sp.spline.points {
                    include_xy(p[0], p[1]);
                }
            }
            for s in &sk.solids {
                if let Some((b_lo, b_hi)) = s.bounds {
                    include_xy(b_lo[0], b_lo[1]);
                    include_xy(b_hi[0], b_hi[1]);
                    max_h = max_h.max((b_hi[2] - b_lo[2]).max(0.0));
                } else if let Make::ExtrudeRegion { outer, height, .. } = &s.solid.make {
                    for p in outer {
                        include_xy(p[0], p[1]);
                    }
                    max_h = max_h.max(*height);
                }
            }
        }
        for m in &self.models {
            for obj in m.objects.iter().filter(|o| o.include) {
                if let Some((b_lo, b_hi)) = obj.bounds {
                    include_xy(b_lo[0], b_lo[1]);
                    include_xy(b_hi[0], b_hi[1]);
                    max_h = max_h.max((b_hi[2] - b_lo[2]).max(0.0));
                } else if let Some(at) = obj.at.or(obj.eval_origin.map(|o| [o[0], o[1]])) {
                    include_xy(at[0], at[1]);
                }
            }
        }
        any.then_some((lo, hi, max_h))
    }

    fn paste_offset(&self, ev: &Evaluated, modeling: bool) -> [f64; 2] {
        if self.from_cut && self.paste_count == 0 {
            return [0.0, 0.0];
        }
        let step = (self.paste_count + if self.from_cut { 0 } else { 1 }) as f64;
        let Some((lo, hi, max_h)) = self.footprint() else {
            return [round_mm(20.0 * step), 0.0];
        };
        let size = [(hi[0] - lo[0]).max(0.0), (hi[1] - lo[1]).max(0.0)];
        let stride = round_mm((size[0] + 10.0).max(20.0));
        let candidate = [round_mm(stride * step), 0.0];
        if modeling {
            return candidate;
        }
        // In Print view, prefer the stepped candidate if it sits clear on the printable bed,
        // otherwise ask `free_spot` for a clear spot on the plate.
        let center = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
        let target = [center[0] + candidate[0], center[1] + candidate[1]];
        let clear = ev.plate.placed_parts().all(|p| {
            let b = p.bounds();
            target[0] + size[0] * 0.5 + 10.0 <= b.min[0]
                || target[0] - size[0] * 0.5 - 10.0 >= b.max[0]
                || target[1] + size[1] * 0.5 + 10.0 <= b.min[1]
                || target[1] - size[1] * 0.5 - 10.0 >= b.max[1]
        });
        let colour_names: Vec<&str> = self.colors.iter().map(|c| c.name.as_str()).collect();
        let nozzles = if colour_names.is_empty() {
            ev.nozzles_for(&[ev.new_object_colour()])
        } else {
            ev.nozzles_for(&colour_names)
        };
        if clear && spot_reached(ev, target, size, max_h, &nozzles) {
            return candidate;
        }
        if let Some(spot) = free_spot(ev, [size[0].max(1.0), size[1].max(1.0)], max_h, &nozzles) {
            return [round_mm(spot[0] - center[0]), round_mm(spot[1] - center[1])];
        }
        candidate
    }

    /// Build the atomic batch of [`Change`]s to paste this clipboard into the current plate.
    pub fn paste(&mut self, c: &Compiled, ev: &Evaluated, modeling: bool) -> Result<PastePlan, String> {
        let first_cut_paste = self.from_cut && self.paste_count == 0;
        let delta = self.paste_offset(ev, modeling);

        let mut changes = Vec::new();
        let mut select_splines = Vec::new();
        let mut select_objects = Vec::new();

        // 1. Restore any referenced print colours that the target plate does not define yet.
        let mut defined_colors: HashSet<String> = c.colors.iter().map(|x| x.name.clone()).collect();
        for def in &self.colors {
            if defined_colors.insert(def.name.clone()) {
                changes.push(Change::Color { name: def.name.clone(), set: Some(def.clone()) });
            }
        }

        // Track names/files taken on the target plate plus anything allocated in this batch.
        let mut taken_instances: HashSet<String> = c
            .instances
            .iter()
            .flat_map(|i| [i.name.clone(), i.script_instance.clone(), split_link(&i.name).0.to_string()])
            .collect();
        let mut taken_files: HashSet<String> = c.instances.iter().map(|i| i.script.file.clone()).collect();
        let mut taken_display: HashSet<String> = c
            .instances
            .iter()
            .flat_map(|i| i.placed.iter())
            .map(|p| p.name.as_ref().unwrap_or(&p.object).clone())
            .collect();

        let mut count_shapes = 0usize;
        let mut count_splines = 0usize;
        let mut count_solids = 0usize;

        // 2. Paste sketches (2D shapes, 2D splines, and sketch-backed 3D solids).
        for clip in &self.sketches {
            let (inst_name, file, mut sketch, is_new, renew) =
                if let Some((file, mut sk, renew)) = plate_edit::sketch_of(c, &clip.source_instance) {
                    if let Some(inst) = c.instance(&clip.source_instance) {
                        apply_extrude_params(&mut sk, &inst.params);
                    }
                    (clip.source_instance.clone(), file, sk, false, renew)
                } else if !taken_instances.contains(&clip.source_instance)
                    && !taken_files.contains(&script_file(&clip.source_instance))
                {
                    let name = clip.source_instance.clone();
                    let file = script_file(&name);
                    taken_instances.insert(name.clone());
                    taken_files.insert(file.clone());
                    (name, file, Sketch::default(), true, false)
                } else {
                    let name = (1..)
                        .map(|i| format!("sketch{i}"))
                        .find(|n| !taken_instances.contains(n) && !taken_files.contains(&script_file(n)))
                        .unwrap();
                    let file = script_file(&name);
                    taken_instances.insert(name.clone());
                    taken_files.insert(file.clone());
                    (name, file, Sketch::default(), true, false)
                };

            let name_free = |sk: &Sketch, n: &str| {
                !sk.splines.iter().any(|s| s.name == n) && !sk.solids.iter().any(|s| s.name == n)
            };

            let mut spline_map: HashMap<String, String> = HashMap::new();
            for sp_clip in &clip.splines {
                let new_name = if first_cut_paste && name_free(&sketch, &sp_clip.spline.name) {
                    sp_clip.spline.name.clone()
                } else {
                    sketch.free_name("spline")
                };
                spline_map.insert(sp_clip.spline.name.clone(), new_name.clone());
                let mut shifted = shift_spline(sp_clip.spline.clone(), delta);
                shifted.name = new_name.clone();
                if sp_clip.standalone {
                    if shifted.shape.is_some() { count_shapes += 1; } else { count_splines += 1; }
                    select_splines.push((inst_name.clone(), new_name));
                }
                sketch.splines.push(shifted);
            }

            let mut solid_overrides: Vec<(String, &ClipSketchSolid)> = Vec::new();
            for cs in &clip.solids {
                let map_ref = |old: &str| -> Result<String, String> {
                    spline_map
                        .get(old)
                        .cloned()
                        .ok_or_else(|| format!("Clipboard sketch solid '{}' is missing spline '{old}'.", cs.solid.name))
                };
                let make = match &cs.solid.make {
                    Make::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall } => Make::Loft {
                        of: of.iter().map(|n| map_ref(n)).collect::<Result<Vec<_>, _>>()?,
                        top: *top,
                        bottom: *bottom,
                        top_chamfer: *top_chamfer,
                        bottom_chamfer: *bottom_chamfer,
                        wall: *wall,
                    },
                    Make::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => Make::Extrude {
                        of: map_ref(of)?,
                        height: *height,
                        top: *top,
                        bottom: *bottom,
                        top_chamfer: *top_chamfer,
                        bottom_chamfer: *bottom_chamfer,
                        taper: *taper,
                        twist: *twist,
                    },
                    Make::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => {
                        let shift_ring = |ring: &[[f64; 2]]| -> Vec<[f64; 2]> {
                            ring.iter().map(|p| [round_mm(p[0] + delta[0]), round_mm(p[1] + delta[1])]).collect()
                        };
                        Make::ExtrudeRegion {
                            z: *z,
                            outer: shift_ring(outer),
                            holes: holes.iter().map(|h| shift_ring(h)).collect(),
                            height: *height,
                            top: *top,
                            bottom: *bottom,
                            top_chamfer: *top_chamfer,
                            bottom_chamfer: *bottom_chamfer,
                            taper: *taper,
                            twist: *twist,
                        }
                    }
                    Make::Lathe { of: s, wall } => Make::Lathe { of: map_ref(s)?, wall: *wall },
                    Make::Sweep { profile, path, path_3d } => Make::Sweep {
                        profile: map_ref(profile)?,
                        path: map_ref(path)?,
                        path_3d: path_3d.iter().map(|p| [p[0] + delta[0], p[1] + delta[1], p[2]]).collect(),
                    },
                    Make::Wall { of, rim, height, thickness, outward, sheet, taper } => {
                        let new_of = map_ref(of)?;
                        let new_rim = if first_cut_paste && name_free(&sketch, rim) {
                            rim.clone()
                        } else {
                            sketch.free_name("rim")
                        };
                        if let Some(base) = sketch.spline(&new_of).cloned() {
                            sketch.splines.push(Spline { name: new_rim.clone(), ..base });
                        }
                        Make::Wall {
                            of: new_of,
                            rim: new_rim,
                            height: *height,
                            thickness: *thickness,
                            outward: *outward,
                            sheet: *sheet,
                            taper: *taper,
                        }
                    }
                };
                sketch.check(&make)?;
                let new_solid_name = if first_cut_paste && name_free(&sketch, &cs.solid.name) {
                    cs.solid.name.clone()
                } else {
                    sketch.free_name(solid_stem(&make))
                };
                sketch.solids.push(Solid { name: new_solid_name.clone(), make });
                solid_overrides.push((new_solid_name.clone(), cs));
                select_objects.push((inst_name.clone(), new_solid_name));
                count_solids += 1;
            }

            changes.extend(sketch::changes(&inst_name, &file, is_new, renew, &sketch));

            for (new_solid_name, cs) in solid_overrides {
                let place = |arg| Change::Place {
                    instance: inst_name.clone(),
                    object: new_solid_name.clone(),
                    arg,
                };
                if let Some(color) = &cs.color {
                    changes.push(place(PlaceArg::Color(Some(color.clone()))));
                }
                if !cs.paint.is_empty() {
                    changes.push(place(PlaceArg::Paint(cs.paint.clone())));
                }
                if !cs.settings.is_empty() {
                    changes.push(place(PlaceArg::Settings(cs.settings.clone())));
                }
                if cs.hidden {
                    changes.push(place(PlaceArg::Hidden(true)));
                }
                let is_sheet = matches!(
                    cs.solid.make,
                    Make::Wall { sheet: true, .. }
                        | Make::Loft { wall: Some(fab_model::sketch::LoftWall { sheet: true, .. }), .. }
                );
                if !cs.print && !is_sheet {
                    changes.push(place(PlaceArg::Print(false)));
                }
                if let Some(dn) = &cs.display_name {
                    let display = if first_cut_paste {
                        dn.clone()
                    } else {
                        unique_copy_name(dn, &mut taken_display)
                    };
                    changes.push(place(PlaceArg::Name(Some(display))));
                }
            }
        }

        // 3. Paste regular 3D models.
        for model in &self.models {
            let (inst_name, file) = if first_cut_paste
                && !taken_instances.contains(&model.source_instance)
                && !taken_files.contains(&script_file(&model.source_instance))
                && split_link(&model.source_instance).1 == 0
            {
                (model.source_instance.clone(), script_file(&model.source_instance))
            } else {
                let name = if !taken_instances.contains(&model.stem) && !taken_files.contains(&script_file(&model.stem)) {
                    model.stem.clone()
                } else {
                    (2u64..)
                        .map(|n| format!("{}_{n}", model.stem))
                        .find(|n| !taken_instances.contains(n) && !taken_files.contains(&script_file(n)))
                        .unwrap()
                };
                let file = script_file(&name);
                (name, file)
            };
            taken_instances.insert(inst_name.clone());
            taken_files.insert(file.clone());

            changes.push(Change::AddInstance {
                file,
                source: Some(model.source.clone()),
                name: Some(inst_name.clone()),
                at: None,
            });

            for (k, v) in &model.params {
                changes.push(Change::Param { instance: inst_name.clone(), name: k.clone(), value: Some(*v) });
            }

            for obj in &model.objects {
                let place = |arg| Change::Place {
                    instance: inst_name.clone(),
                    object: obj.object.clone(),
                    arg,
                };
                if !obj.include {
                    changes.push(place(PlaceArg::Show(false)));
                    continue;
                }
                if let Some(orig) = obj.at.or(obj.eval_origin.map(|o| [o[0], o[1]])) {
                    changes.push(place(PlaceArg::At(Some([
                        round_mm(orig[0] + delta[0]),
                        round_mm(orig[1] + delta[1]),
                    ]))));
                }
                if !obj.drop {
                    changes.push(place(PlaceArg::Drop(false)));
                    changes.push(place(PlaceArg::Z(round_mm(obj.z))));
                }
                if obj.rotate.iter().any(|v| v.abs() > 1e-9) {
                    changes.push(place(PlaceArg::Rotate(obj.rotate)));
                }
                if obj.scale.iter().any(|k| (k - 1.0).abs() > 1e-9) {
                    changes.push(place(PlaceArg::Scale(obj.scale)));
                }
                if let Some(color) = &obj.color {
                    changes.push(place(PlaceArg::Color(Some(color.clone()))));
                }
                if !obj.paint.is_empty() {
                    changes.push(place(PlaceArg::Paint(obj.paint.clone())));
                }
                if !obj.print {
                    changes.push(place(PlaceArg::Print(false)));
                }
                if obj.hidden {
                    changes.push(place(PlaceArg::Hidden(true)));
                }
                if !obj.settings.is_empty() {
                    changes.push(place(PlaceArg::Settings(obj.settings.clone())));
                }
                if first_cut_paste {
                    if let Some(dn) = &obj.display_name {
                        taken_display.insert(dn.clone());
                        changes.push(place(PlaceArg::Name(Some(dn.clone()))));
                    }
                } else {
                    let base = obj.display_name.as_deref().unwrap_or(&obj.object);
                    if taken_display.contains(base) {
                        let display = unique_copy_name(base, &mut taken_display);
                        changes.push(place(PlaceArg::Name(Some(display))));
                    } else if let Some(dn) = &obj.display_name {
                        taken_display.insert(dn.clone());
                        changes.push(place(PlaceArg::Name(Some(dn.clone()))));
                    } else {
                        taken_display.insert(obj.object.clone());
                    }
                }
                select_objects.push((inst_name.clone(), obj.object.clone()));
                count_solids += 1;
            }
        }

        self.paste_count += 1;
        let summary = describe_counts("Pasted", count_shapes, count_splines, count_solids);
        Ok(PastePlan { changes, select_splines, select_objects, summary })
    }
}

fn unique_copy_name(base: &str, taken: &mut HashSet<String>) -> String {
    let candidate = format!("{base} copy");
    let chosen = if !taken.contains(&candidate) {
        candidate
    } else {
        (2u64..)
            .map(|n| format!("{base} copy {n}"))
            .find(|n| !taken.contains(n))
            .unwrap()
    };
    taken.insert(chosen.clone());
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab::api::{ShapeKind, SketchShape};
    use fab_model::{eval::Evaluator, FabModel};
    use fab_plate::machine::Machine;

    fn empty_model() -> (FabModel, Evaluator) {
        let model = FabModel::new("plate");
        let evaluator = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        (model, evaluator)
    }

    fn apply(
        model: &mut FabModel,
        eval: &mut Evaluator,
        label: &str,
        changes: &[Change],
    ) -> (Compiled, Evaluated) {
        let (_, update) = model
            .apply(eval, label, model.head(), changes, None)
            .unwrap_or_else(|e| panic!("{label} failed: {e}"));
        update.expect("apply publishes update")
    }

    fn circle_spline(name: &str, cx: f64, cy: f64, r: f64, z: f64) -> Spline {
        let shape = SketchShape {
            kind: ShapeKind::Circle,
            center: [cx, cy],
            size: [r, r],
            corner: 0.0,
            sides: 6,
            turn: 0.0,
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        Spline { name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(shape.to_text()), plane: None, project: None }
    }

    fn rect_spline(name: &str, cx: f64, cy: f64, w: f64, h: f64, corner: f64, z: f64) -> Spline {
        let shape = SketchShape {
            kind: ShapeKind::Rect,
            center: [cx, cy],
            size: [w, h],
            corner,
            sides: 4,
            turn: 0.0,
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        Spline { name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(shape.to_text()), plane: None, project: None }
    }

    fn api_spline(instance: &str, s: &Spline) -> SketchSpline {
        SketchSpline {
            instance: instance.into(),
            name: s.name.clone(),
            points: s.points.clone(),
            z: s.z,
            smooth: s.smooth,
            closed: s.closed,
            handles: s.handles.clone(),
            shape: s.shape.as_deref().and_then(SketchShape::from_text),
            text: s.shape.as_deref().and_then(SketchText::from_text),
            plane: s.plane.map(|pl| fab::api::SketchPlane { origin: pl.origin, u: pl.u, v: pl.v, normal: pl.normal }),
            project: s.project.as_ref().map(|pr| fab::api::SketchProject { target: pr.target.clone(), dir: pr.dir }),
        }
    }

    #[test]
    fn copy_and_paste_2d_shape_and_freeform_spline_shifts_points_and_shape_center() {
        let (mut model, mut eval) = empty_model();
        let circle = circle_spline("spline1", 80.0, 90.0, 15.0, -12.0);
        let freeform = Spline {
            name: "spline2".into(),
            points: vec![[60.0, 120.0], [80.0, 130.0], [100.0, 122.0]],
            z: 5.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: None,
            project: None,
        };
        let sk = Sketch { splines: vec![circle.clone(), freeform.clone()], solids: Vec::new(), tail: Vec::new() };
        let (c, ev) = apply(&mut model, &mut eval, "add sketch", &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));

        let sel = vec![api_spline("sketch1", &circle), api_spline("sketch1", &freeform)];
        let (mut clip, cut_changes, _) = capture(&c, &ev, &sel, &[], false).expect("copy 2d");
        assert!(cut_changes.is_empty());

        let plan1 = clip.paste(&c, &ev, true).expect("first paste");
        assert_eq!(plan1.select_splines.len(), 2);
        assert!(plan1.select_objects.is_empty());
        let (c, ev) = apply(&mut model, &mut eval, "paste 1", &plan1.changes);

        let (_, after1, _) = plate_edit::sketch_of(&c, "sketch1").expect("sketch1 present");
        assert_eq!(after1.splines.len(), 4);
        let pasted_circle = after1.spline(&plan1.select_splines[0].1).expect("pasted circle");
        let pasted_free = after1.spline(&plan1.select_splines[1].1).expect("pasted freeform");
        let sh = SketchShape::from_text(pasted_circle.shape.as_deref().unwrap()).expect("circle shape preserved");
        assert_eq!(sh.kind, ShapeKind::Circle);
        assert!((pasted_circle.z - (-12.0)).abs() < 1e-6, "negative Z preserved");
        let dx = sh.center[0] - 80.0;
        assert!(dx >= 20.0, "first paste shifts right: dx={dx}");
        assert!((sh.center[1] - 90.0).abs() < 1e-6);
        assert!((pasted_circle.centre()[0] - sh.center[0]).abs() < 0.05, "points shifted alongside shape center");
        assert!(!pasted_free.closed && pasted_free.smooth);
        assert!((pasted_free.points[0][0] - (60.0 + dx)).abs() < 0.01);

        // Second paste steps further so copies never stack on top of each other.
        let plan2 = clip.paste(&c, &ev, true).expect("second paste");
        let (c, _) = apply(&mut model, &mut eval, "paste 2", &plan2.changes);
        let (_, after2, _) = plate_edit::sketch_of(&c, "sketch1").expect("sketch1 present");
        let pasted_circle2 = after2.spline(&plan2.select_splines[0].1).expect("second pasted circle");
        let sh2 = SketchShape::from_text(pasted_circle2.shape.as_deref().unwrap()).unwrap();
        assert!((sh2.center[0] - (80.0 + 2.0 * dx)).abs() < 0.01);
    }

    #[test]
    fn cut_and_paste_2d_shape_restores_in_place_and_removes_empty_sketch() {
        let (mut model, mut eval) = empty_model();
        let circle = circle_spline("spline1", 100.0, 110.0, 12.0, -4.0);
        let sk = Sketch { splines: vec![circle.clone()], solids: Vec::new(), tail: Vec::new() };
        let (c, ev) = apply(&mut model, &mut eval, "add sketch", &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));

        let (mut clip, cut_changes, _) = capture(&c, &ev, &[api_spline("sketch1", &circle)], &[], true).expect("cut");
        let (c, ev) = apply(&mut model, &mut eval, "cut", &cut_changes);
        assert!(c.instances.is_empty(), "cutting the last spline removes the empty sketch");

        // First paste after Cut restores exact position and name.
        let plan1 = clip.paste(&c, &ev, true).expect("paste 1");
        let (c, ev) = apply(&mut model, &mut eval, "paste 1", &plan1.changes);
        let (_, restored, _) = plate_edit::sketch_of(&c, "sketch1").expect("sketch1 restored");
        let sp = restored.spline("spline1").expect("spline1 restored");
        let sh = SketchShape::from_text(sp.shape.as_deref().unwrap()).unwrap();
        assert!((sh.center[0] - 100.0).abs() < 1e-6 && (sh.center[1] - 110.0).abs() < 1e-6);
        assert!((sp.z - (-4.0)).abs() < 1e-6);

        // Second paste after Cut offsets to a fresh copy.
        let plan2 = clip.paste(&c, &ev, true).expect("paste 2");
        let (c, _) = apply(&mut model, &mut eval, "paste 2", &plan2.changes);
        let (_, both, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        assert_eq!(both.splines.len(), 2);
        let sp2 = both.spline(&plan2.select_splines[0].1).unwrap();
        let sh2 = SketchShape::from_text(sp2.shape.as_deref().unwrap()).unwrap();
        assert!(sh2.center[0] > 120.0);
    }

    #[test]
    fn copy_and_cut_sketch_3d_solid_preserves_siblings_bevels_and_param_overrides() {
        let (mut model, mut eval) = empty_model();
        let rect = rect_spline("spline1", 80.0, 90.0, 30.0, 20.0, 4.0, -5.0);
        let circ = circle_spline("spline2", 160.0, 90.0, 12.0, 0.0);
        let sk = Sketch {
            splines: vec![rect, circ],
            solids: vec![
                Solid {
                    name: "extrude1".into(),
                    make: Make::Extrude {
                        of: "spline1".into(),
                        height: 18.0,
                        top: 2.0,
                        bottom: 3.0,
                        top_chamfer: false,
                        bottom_chamfer: true,
                        taper: [0.85, 0.85],
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude2".into(),
                    make: Make::Extrude {
                        of: "spline2".into(),
                        height: 10.0,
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
        let _ = apply(&mut model, &mut eval, "add sketch", &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));
        // Override extrude1_height via Change::Param (metres) to 28mm.
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "override height",
            &[Change::Param { instance: "sketch1".into(), name: "extrude1_height".into(), value: Some(0.028) }],
        );

        let e1_part = resolve_part_ids(&c, &[("sketch1".into(), "extrude1".into())]);
        assert_eq!(e1_part.len(), 1);
        let (mut clip, _, _) = capture(&c, &ev, &[], &e1_part, false).expect("copy extrude1");
        let plan = clip.paste(&c, &ev, true).expect("paste extrude1");
        assert!(plan.select_splines.is_empty(), "3D solid paste selects the 3D solid, not helper splines");
        assert_eq!(plan.select_objects.len(), 1);
        let (c, ev) = apply(&mut model, &mut eval, "paste extrude1", &plan.changes);

        let (_, after, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        assert_eq!(after.solids.len(), 3, "sibling extrude2 is not duplicated");
        let pasted_name = &plan.select_objects[0].1;
        let pasted = after.solids.iter().find(|s| s.name == *pasted_name).expect("pasted solid exists");
        match &pasted.make {
            Make::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist: _ } => {
                assert_ne!(of, "spline1", "pasted solid uses its own remapped spline");
                assert!((*height - 28.0).abs() < 0.01, "param override height baked in: {height}");
                assert!((*top - 2.0).abs() < 0.01 && !*top_chamfer, "top round bevel preserved");
                assert!((*bottom - 3.0).abs() < 0.01 && *bottom_chamfer, "bottom chamfer preserved");
                assert!((taper[0] - 0.85).abs() < 1e-6 && (taper[1] - 0.85).abs() < 1e-6, "taper preserved");
                let sp = after.spline(of).expect("remapped spline exists");
                assert!((sp.z - (-5.0)).abs() < 1e-6);
                let sh = SketchShape::from_text(sp.shape.as_deref().unwrap()).unwrap();
                assert!(sh.center[0] > 110.0, "pasted solid's shape center shifted");
            }
            other => panic!("expected Extrude, got {other:?}"),
        }
        let resolved = resolve_part_ids(&c, &plan.select_objects);
        assert_eq!(resolved.len(), 1);
        assert!(ev.plate.placed_parts().any(|p| p.object == resolved[0]), "resolved part ID exists in evaluated plate");

        // Now Cut extrude1: removes extrude1 and spline1, leaves extrude2 & pasted solid untouched.
        let e1_part = resolve_part_ids(&c, &[("sketch1".into(), "extrude1".into())]);
        let (mut cut_clip, cut_changes, _) = capture(&c, &ev, &[], &e1_part, true).expect("cut extrude1");
        let (c, ev) = apply(&mut model, &mut eval, "cut extrude1", &cut_changes);
        let (_, after_cut, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        assert_eq!(after_cut.solids.len(), 2);
        assert!(after_cut.spline("spline1").is_none());
        assert!(after_cut.solids.iter().any(|s| s.name == "extrude2"));

        let restore_plan = cut_clip.paste(&c, &ev, true).expect("restore cut extrude1");
        let (c, _) = apply(&mut model, &mut eval, "restore extrude1", &restore_plan.changes);
        let (_, restored, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        assert!(restored.solids.iter().any(|s| s.name == "extrude1"));
    }

    #[test]
    fn copy_and_cut_sketch_wall_and_loft_solids() {
        let (mut model, mut eval) = empty_model();
        let base = circle_spline("spline1", 80.0, 80.0, 14.0, 0.0);
        let rim = Spline { name: "rim1".into(), ..base.clone() };
        let lo = circle_spline("spline2", 150.0, 80.0, 14.0, 0.0);
        let hi = circle_spline("spline3", 150.0, 80.0, 8.0, 20.0);
        let sk = Sketch {
            splines: vec![base, rim, lo.clone(), hi],
            solids: vec![
                Solid {
                    name: "wall1".into(),
                    make: Make::Wall {
                        of: "spline1".into(),
                        rim: "rim1".into(),
                        height: 16.0,
                        thickness: 2.0,
                        outward: true,
                        sheet: false,
                        taper: [1.0, 1.0],
                    },
                },
                Solid {
                    name: "loft1".into(),
                    make: Make::Loft {
                        of: vec!["spline2".into(), "spline3".into()],
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        wall: None,
                    },
                },
            ],
            tail: Vec::new(),
        };
        let (c, ev) = apply(&mut model, &mut eval, "add wall+loft", &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));

        // Copy+Paste Wall: generates a fresh rim spline synced to top.
        let wall_parts = resolve_part_ids(&c, &[("sketch1".into(), "wall1".into())]);
        let (mut clip, _, _) = capture(&c, &ev, &[], &wall_parts, false).expect("copy wall");
        let plan = clip.paste(&c, &ev, true).expect("paste wall");
        let (c, ev) = apply(&mut model, &mut eval, "paste wall", &plan.changes);
        let (_, after, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        let pasted_wall = after.solids.iter().find(|s| s.name == plan.select_objects[0].1).unwrap();
        if let Make::Wall { of, rim, height, .. } = &pasted_wall.make {
            assert_ne!(of, "spline1");
            assert_ne!(rim, "rim1");
            let rim_sp = after.spline(rim).expect("fresh rim spline synced");
            assert!((rim_sp.z - *height).abs() < 1e-6);
        } else {
            panic!("expected Wall");
        }

        // Cut ONLY spline2 from loft1: loft1 breaks and is dropped, but spline3 MUST survive.
        let (_, cut_changes, _) = capture(&c, &ev, &[api_spline("sketch1", &lo)], &[], true).expect("cut spline2");
        let (c, _) = apply(&mut model, &mut eval, "cut spline2", &cut_changes);
        let (_, after_cut, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        assert!(after_cut.spline("spline2").is_none());
        assert!(after_cut.spline("spline3").is_some(), "unselected loft section must stay");
        assert!(!after_cut.solids.iter().any(|s| s.name == "loft1"));
    }

    #[test]
    fn copy_cut_and_cross_plate_paste_regular_3d_model_with_params_and_negative_z() {
        let script = format!(
            "{}let width = param(20mm, min: 5mm, max: 100mm)\nlet body = m.box({{size: [width 15mm 10mm]}})\nobject(body)\n",
            fab_model::program::EMPTY
        );
        let mut model = FabModel::with_script("plate_a", "box1.cad.splash", &script);
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        model.evaluate(&mut eval, None).unwrap();

        let cobalt = ColorDef { name: "Cobalt".into(), rgb: Some(0x2244ccff), at: Vec::new(), material: Some("PLA".into()) };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "configure box",
            &[
                Change::Color { name: "Cobalt".into(), set: Some(cobalt) },
                Change::Param { instance: "box1".into(), name: "width".into(), value: Some(0.035) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::At(Some([100.0, 110.0])) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::Drop(false) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::Z(-25.0) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::Rotate([0.0, 0.0, 45.0]) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::Scale([1.5, 1.0, 1.0]) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::Color(Some("Cobalt".into())) },
                Change::Place { instance: "box1".into(), object: "body".into(), arg: PlaceArg::Setting { key: "wall_loops".into(), value: Some("4".into()) } },
            ],
        );

        let part = vec!["box1/body".to_string()];
        let (mut clip, _, _) = capture(&c, &ev, &[], &part, false).expect("copy 3d model");

        // Paste on same plate.
        let plan = clip.paste(&c, &ev, true).expect("paste 3d model");
        let (c, ev) = apply(&mut model, &mut eval, "paste 3d", &plan.changes);
        assert_eq!(c.instances.len(), 2);
        let new_inst_name = &plan.select_objects[0].0;
        let new_inst = c.instance(new_inst_name).expect("new instance exists");
        assert_eq!(new_inst.params, vec![("width".to_string(), 0.035)]);
        let p = &new_inst.placed[0];
        assert!(!p.drop && (p.z - (-25.0)).abs() < 1e-6);
        assert_eq!(p.rotate, [0.0, 0.0, 45.0]);
        assert_eq!(p.scale, [1.5, 1.0, 1.0]);
        assert_eq!(p.color.as_deref(), Some("Cobalt"));
        assert!(p.settings.iter().any(|(k, v)| k == "wall_loops" && v == "4"));
        assert!(p.at.unwrap()[0] > 120.0, "copy shifts away from original");

        // Cross-plate paste onto a completely empty plate restores script, colour, params & negative Z.
        let (mut plate_b, mut eval_b) = empty_model();
        let (c_b, ev_b) = plate_b.evaluate(&mut eval_b, None).unwrap();
        let plan_b = clip.paste(&c_b, &ev_b, true).expect("cross-plate paste");
        let (c_b, _) = apply(&mut plate_b, &mut eval_b, "paste on plate B", &plan_b.changes);
        assert_eq!(c_b.instances.len(), 1);
        assert!(c_b.colors.iter().any(|col| col.name == "Cobalt"));
        assert_eq!(c_b.instances[0].params, vec![("width".to_string(), 0.035)]);
        assert!(!c_b.instances[0].placed[0].drop && (c_b.instances[0].placed[0].z - (-25.0)).abs() < 1e-6);

        // Cut + Paste on original plate restores exact coordinates & removes source first.
        let (mut cut_clip, cut_changes, _) = capture(&c, &ev, &[], &part, true).expect("cut box1");
        let (c, ev) = apply(&mut model, &mut eval, "cut box1", &cut_changes);
        assert!(c.instance("box1").is_none());
        let restore = cut_clip.paste(&c, &ev, true).expect("restore box1");
        let (c, _) = apply(&mut model, &mut eval, "restore box1", &restore.changes);
        let restored = c.instance("box1").expect("box1 restored with original name");
        assert_eq!(restored.placed[0].at, Some([100.0, 110.0]));
        assert!(!restored.placed[0].drop && (restored.placed[0].z - (-25.0)).abs() < 1e-6);
    }

    #[test]
    fn mixed_selection_and_multi_object_partial_copy() {
        let multi = format!(
            "{}let base = m.box({{size: [30mm 30mm 6mm]}})\nlet lid = m.box({{size: [30mm 30mm 4mm] at: [45mm 0 0]}})\nobject(base)\nobject(lid)\n",
            fab_model::program::EMPTY
        );
        let mut model = FabModel::with_script("mix", "enclosure.cad.splash", &multi);
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        model.evaluate(&mut eval, None).unwrap();

        let star = circle_spline("spline1", 60.0, 60.0, 10.0, 0.0);
        let sk = Sketch { splines: vec![star.clone()], solids: Vec::new(), tail: Vec::new() };
        let (c, ev) = apply(&mut model, &mut eval, "add sketch", &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));

        // Select ONLY `enclosure/lid` (not `base`) AND the 2D shape `sketch1/spline1`.
        let (mut clip, _, _) = capture(&c, &ev, &[api_spline("sketch1", &star)], &["enclosure/lid".into()], false).expect("mixed copy");
        let plan = clip.paste(&c, &ev, true).expect("mixed paste");
        assert_eq!(plan.select_splines.len(), 1);
        assert_eq!(plan.select_objects.len(), 1);
        assert_eq!(plan.select_objects[0].1, "lid");
        let (c, ev) = apply(&mut model, &mut eval, "mixed paste", &plan.changes);

        let pasted_inst = &plan.select_objects[0].0;
        let pasted_parts: Vec<&str> = ev
            .plate
            .placed_parts()
            .filter(|p| p.object.starts_with(&format!("{pasted_inst}/")))
            .map(|p| p.object.as_str())
            .collect();
        assert_eq!(pasted_parts, vec![format!("{pasted_inst}/lid")], "unselected `base` object is omitted from pasted copy");
        let (_, sk_after, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        assert_eq!(sk_after.splines.len(), 2, "2D shape pasted alongside 3D model");
    }

    #[test]
    fn extrude_region_brep_union_holed_frame_segments_and_clipboard() {
        use fab::tools::sketch_regions::{cached_arrangement, SegmentCompose};

        let make_rect = |name: &str, cx: f64, cy: f64, w: f64, h: f64, z: f64| -> Spline {
            let sh = SketchShape { kind: ShapeKind::Rect, center: [cx, cy], size: [w, h], corner: 0.0, sides: 4, turn: 0.0, height: 0.0 };
            let (points, smooth) = sh.outline();
            Spline { name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(sh.to_text()), plane: None, project: None }
        };

        // 1. Overlapping circles union -> ExtrudeRegion (straight & tapered) AND crossing-rectangles L/plus union with independent top round bevel + bottom chamfer + taper + negative Z.
        let c1 = circle_spline("spline1", 100.0, 100.0, 20.0, -10.0);
        let c2 = circle_spline("spline2", 120.0, 100.0, 20.0, -10.0);
        let api_circles = vec![api_spline("sketch1", &c1), api_spline("sketch1", &c2)];
        let arr = cached_arrangement(&api_circles);
        assert_eq!(arr.clusters.len(), 1);
        assert_eq!(arr.clusters[0].regions.len(), 3, "two overlapping circles form 3 elementary fills");
        let all_reg_ids: Vec<_> = arr.clusters[0].regions.iter().map(|r| r.id).collect();
        let union = arr.compose_regions(&all_reg_ids);
        assert_eq!(union.len(), 1, "union of all 3 regions collapses into 1 figure-8 region");
        assert!(union[0].holes.is_empty());

        // Also test closed-segment composition of the two outer arcs of the overlapping circles.
        let outer_segs: Vec<_> = arr.clusters[0].segments.iter()
            .filter(|s| s.points.iter().any(|p| p[0] < 85.0 || p[0] > 135.0))
            .map(|s| s.id)
            .collect();
        assert_eq!(outer_segs.len(), 2, "two outer arcs found");
        match arr.compose_segments(&outer_segs) {
            SegmentCompose::Closed(regs) => assert_eq!(regs.len(), 1, "two outer arcs close into 1 union region"),
            other => panic!("expected Closed segment composition, got {other:?}"),
        }

        // Crossing rectangles union (plus-sign shape) with independent top fillet, bottom chamfer, taper, negative Z!
        let rx = make_rect("spline5", 50.0, 100.0, 40.0, 16.0, -10.0);
        let ry = make_rect("spline6", 50.0, 100.0, 16.0, 40.0, -10.0);
        let api_plus = vec![api_spline("sketch1", &rx), api_spline("sketch1", &ry)];
        let arr_plus = cached_arrangement(&api_plus);
        assert_eq!(arr_plus.clusters[0].regions.len(), 5, "crossing rectangles split into 5 fills");
        let plus_ids: Vec<_> = arr_plus.clusters[0].regions.iter().map(|r| r.id).collect();
        let plus_union = arr_plus.compose_regions(&plus_ids);
        assert_eq!(plus_union.len(), 1, "5 regions merge into 1 plus-sign shape");

        // 2. Circle inside rectangle -> holed frame ExtrudeRegion (both straight + bevels AND tapered).
        let rect = make_rect("spline3", 180.0, 100.0, 40.0, 30.0, 0.0);
        let hole_c = circle_spline("spline4", 180.0, 100.0, 8.0, 0.0);
        let api_holed = vec![api_spline("sketch1", &rect), api_spline("sketch1", &hole_c)];
        let arr_h = cached_arrangement(&api_holed);
        let frame_reg = arr_h.clusters[0].regions.iter().find(|r| r.holes.len() == 1).expect("holed frame region");
        let frame_composed = arr_h.compose_regions(&[frame_reg.id]);
        assert_eq!(frame_composed.len(), 1);
        assert_eq!(frame_composed[0].holes.len(), 1);

        let sk = Sketch {
            splines: vec![c1, c2, rect, hole_c, rx, ry],
            solids: vec![
                Solid {
                    name: "extrude1".into(),
                    make: Make::ExtrudeRegion {
                        z: plus_union[0].z,
                        outer: plus_union[0].outer.clone(),
                        holes: plus_union[0].holes.clone(),
                        height: 20.0,
                        top: 2.0,
                        bottom: 1.5,
                        top_chamfer: false,
                        bottom_chamfer: true,
                        taper: [0.85, 0.85],
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude2".into(),
                    make: Make::ExtrudeRegion {
                        z: frame_composed[0].z,
                        outer: frame_composed[0].outer.clone(),
                        holes: frame_composed[0].holes.clone(),
                        height: 15.0,
                        top: 1.5,
                        bottom: 1.0,
                        top_chamfer: false,
                        bottom_chamfer: true,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude3".into(),
                    make: Make::ExtrudeRegion {
                        z: frame_composed[0].z,
                        outer: frame_composed[0].outer.clone(),
                        holes: frame_composed[0].holes.clone(),
                        height: 15.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [0.85, 0.85],
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude4".into(),
                    make: Make::ExtrudeRegion {
                        z: union[0].z,
                        outer: union[0].outer.clone(),
                        holes: union[0].holes.clone(),
                        height: 20.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [0.85, 0.85],
                        twist: 0.0,
                    },
                },
            ],
            tail: Vec::new(),
        };

        // Round-trip source -> parse preserves all geometry, holes, bevel styles, taper, negative Z.
        let src = sk.source();
        let parsed = Sketch::parse(&src).expect("ExtrudeRegion sketch parses cleanly");
        assert_eq!(parsed.solids.len(), 4);
        if let Make::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, .. } = &parsed.solids[0].make {
            assert!((*z - (-10.0)).abs() < 1e-3);
            assert_eq!(outer.len(), plus_union[0].outer.len());
            assert!(holes.is_empty());
            assert!((*height - 20.0).abs() < 1e-3);
            assert!((*top - 2.0).abs() < 1e-3 && !*top_chamfer);
            assert!((*bottom - 1.5).abs() < 1e-3 && *bottom_chamfer);
            assert!((taper[0] - 0.85).abs() < 1e-6 && (taper[1] - 0.85).abs() < 1e-6);
        } else {
            panic!("expected ExtrudeRegion for extrude1");
        }
        if let Make::ExtrudeRegion { holes, .. } = &parsed.solids[1].make {
            assert_eq!(holes.len(), 1, "hole loop preserved across source/parse round-trip");
        } else {
            panic!("expected ExtrudeRegion for extrude2");
        }

        // Real B-rep evaluation of all four ExtrudeRegion solids.
        let (mut model, mut eval) = empty_model();
        let (c, ev) = apply(&mut model, &mut eval, "add composed regions", &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));
        let _inst = c.instance("sketch1").expect("sketch1 compiled");

        let parts: Vec<_> = ev.plate.placed_parts().collect();
        assert_eq!(parts.len(), 4, "all 4 ExtrudeRegion B-rep solids evaluated cleanly");
        let part_for = |obj: &str| {
            let pid = resolve_part_ids(&c, &[("sketch1".into(), obj.into())]);
            assert_eq!(pid.len(), 1, "resolved single part id for {obj}");
            parts.iter().find(|p| p.object == pid[0]).unwrap_or_else(|| panic!("{obj} part"))
        };
        let p1 = part_for("extrude1");
        let b1 = p1.bounds();
        assert!((b1.min[2] - (-10.0)).abs() < 0.2 && (b1.max[2] - 10.0).abs() < 0.2, "extrude1 Z bounds [-10, +10], got {:?}", (b1.min[2], b1.max[2]));
        assert!(p1.mesh.triangles.len() >= 12, "extrude1 produces non-empty triangulated B-rep mesh");

        let p2 = part_for("extrude2");
        let b2 = p2.bounds();
        assert!((b2.min[2] - 0.0).abs() < 0.2 && (b2.max[2] - 15.0).abs() < 0.2, "extrude2 Z bounds [0, 15], got {:?}", (b2.min[2], b2.max[2]));
        // Compute signed mesh volume of extrude2 to prove the through-hole was actually cut out!
        let mesh_volume = |positions: &[[f64; 3]], triangles: &[[u32; 3]]| -> f64 {
            let mut v = 0.0f64;
            for tri in triangles {
                let a = positions[tri[0] as usize];
                let b = positions[tri[1] as usize];
                let c = positions[tri[2] as usize];
                v += a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
            }
            v.abs() / 6.0
        };
        let vol2 = mesh_volume(&p2.mesh.positions, &p2.mesh.triangles);
        let solid_rect_vol = 40.0 * 30.0 * 15.0; // 18000 mm^3
        let expected_holed_vol = (40.0 * 30.0 - std::f64::consts::PI * 64.0) * 15.0; // ~14984 mm^3 (slightly less with bevels)
        assert!(vol2 > 12000.0 && vol2 < solid_rect_vol - 2000.0, "holed frame volume {vol2} should reflect the through-hole (expected ~{expected_holed_vol}, solid {solid_rect_vol})");

        let p3 = part_for("extrude3");
        let vol3 = mesh_volume(&p3.mesh.positions, &p3.mesh.triangles);
        assert!(vol3 > 8000.0 && vol3 < solid_rect_vol - 2500.0, "tapered holed frame volume {vol3} valid");

        let p4 = part_for("extrude4");
        assert!(p4.mesh.triangles.len() >= 24, "figure-8 overlapping circles tapered solid evaluated cleanly");

        // 3. Copy + Paste of holed ExtrudeRegion preserves holes, bevels, and shifts XY cleanly; Cut + Paste restores in place.
        let e2_ids = resolve_part_ids(&c, &[("sketch1".into(), "extrude2".into())]);
        let (mut clip, _, _) = capture(&c, &ev, &[], &e2_ids, false).expect("copy ExtrudeRegion");
        let plan = clip.paste(&c, &ev, true).expect("paste ExtrudeRegion");
        let (c, ev) = apply(&mut model, &mut eval, "paste ExtrudeRegion", &plan.changes);
        let (_, sk_after, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        let pasted_name = &plan.select_objects[0].1;
        let pasted_solid = sk_after.solids.iter().find(|s| s.name == *pasted_name).expect("pasted ExtrudeRegion solid");
        if let Make::ExtrudeRegion { outer, holes, top, bottom, top_chamfer, bottom_chamfer, .. } = &pasted_solid.make {
            assert_eq!(holes.len(), 1, "pasted ExtrudeRegion keeps its hole");
            assert!((*top - 1.5).abs() < 1e-3 && !*top_chamfer);
            assert!((*bottom - 1.0).abs() < 1e-3 && *bottom_chamfer);
            let orig_cx = frame_composed[0].outer.iter().map(|p| p[0]).sum::<f64>() / frame_composed[0].outer.len() as f64;
            let new_cx = outer.iter().map(|p| p[0]).sum::<f64>() / outer.len() as f64;
            assert!(new_cx > orig_cx + 10.0, "pasted ExtrudeRegion shifted right: {orig_cx} -> {new_cx}");
        } else {
            panic!("expected ExtrudeRegion after paste");
        }
        let pasted_ids = resolve_part_ids(&c, &[("sketch1".into(), pasted_name.clone())]);
        assert!(ev.plate.placed_parts().any(|p| p.object == pasted_ids[0]));

        // Cut + Paste restores exact position.
        let e1_ids = resolve_part_ids(&c, &[("sketch1".into(), "extrude1".into())]);
        let (mut cut_clip, cut_changes, _) = capture(&c, &ev, &[], &e1_ids, true).expect("cut ExtrudeRegion");
        let (c, ev) = apply(&mut model, &mut eval, "cut ExtrudeRegion", &cut_changes);
        assert!(!ev.plate.placed_parts().any(|p| p.object == e1_ids[0]));
        let restore = cut_clip.paste(&c, &ev, true).expect("restore ExtrudeRegion");
        let (c, _) = apply(&mut model, &mut eval, "restore ExtrudeRegion", &restore.changes);
        let (_, sk_restored, _) = plate_edit::sketch_of(&c, "sketch1").unwrap();
        let restored = sk_restored.solids.iter().find(|s| s.name == restore.select_objects[0].1).expect("restored ExtrudeRegion");
        if let Make::ExtrudeRegion { z, taper, .. } = &restored.make {
            assert!((*z - (-10.0)).abs() < 1e-3 && (taper[0] - 0.85).abs() < 1e-6 && (taper[1] - 0.85).abs() < 1e-6);
        } else {
            panic!("expected restored ExtrudeRegion");
        }
    }
}
