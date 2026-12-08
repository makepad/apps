//! Colour and brush edits, assembled on the model worker against its latest document: the
//! print colour a painted material prints as is the project's (the object's placement); a
//! brush stroke is one record in the object's strokes file
//! (`fab_model::program::STROKES_EXTENSION`), read by its script with `m.strokes`.

use fab::api::{PaintPattern, PaintTarget, PartAction, PatternKind};
use fab_ai::out::{mm3, text};
use fab_model::{eval::Evaluated, program::Compiled, Change, Edit, PlaceArg};
use makepad_script::syntax;

/// sRGB 0xRRGGBBff of a linear colour.
fn srgb(rgb: [f32; 3]) -> u32 {
    let byte = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let e = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (e * 255.0).round() as u32
    };
    (byte(rgb[0]) << 24) | (byte(rgb[1]) << 16) | (byte(rgb[2]) << 8) | 0xff
}

/// The paint pairs with `rgb` printing as print colour `name`: its pair replaced, or added;
/// the others kept.
pub fn merge_paint(old: &[(u32, String)], rgb: u32, name: &str) -> Vec<(u32, String)> {
    let mut out = old.to_vec();
    match out.iter_mut().find(|(c, _)| *c | 0xff == rgb | 0xff) {
        Some(pair) => pair.1 = name.to_string(),
        None => out.push((rgb, name.to_string())),
    }
    out
}

/// A paint material of `rgb`, printing as print colour `name` when given.
fn material(rgb: &[f32; 3], name: Option<&str>) -> String {
    let [r, g, b] = rgb;
    match name {
        Some(n) => format!("Material{{albedo: [{r} {g} {b}] name: {}}}", makepad_script::syntax::write::quote(n)),
        None => format!("Material{{albedo: [{r} {g} {b}]}}"),
    }
}

/// The edits pairing `object`'s painted colour values `rgbs` with print colour `name`, adding
/// the colour to the project when it has none of that name.
fn paint_as(c: &Compiled, ev: &Evaluated, object: &str, rgbs: &[[f32; 3]], name: &str, color: Option<Change>) -> Result<Vec<Change>, String> {
    let (inst, solid) = c.part(object).ok_or("The part is no longer on the plate")?;
    let placed = inst.placed_of(solid).ok_or("The part is no longer on the plate")?;
    let old: Vec<(u32, String)> = placed.paint.iter().map(|(c, n)| (srgb(*c), n.clone())).collect();
    let mut edits: Vec<Change> = color.into_iter().collect();
    if edits.is_empty() && !ev.colors.iter().any(|c| c.name == name) {
        edits.push(Change::Color { name: name.into(), set: Some(fab_model::project::ColorDef::new(name)) });
    }
    let paint = rgbs.iter().fold(old, |paint, rgb| merge_paint(&paint, srgb(*rgb), name));
    edits.push(Change::place(c, object, PlaceArg::Paint(paint)).ok_or("The part's object is gone")?);
    Ok(edits)
}

/// Inverse of the evaluated model-to-plate affine (model and plate both mm).
pub fn inverse(m: &[[f64; 4]; 3]) -> Option<[[f64; 4]; 3]> {
    let a = |r: usize, c: usize| m[r][c];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0)) + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if !det.is_finite() || det.abs() < 1e-12 { return None; }
    let mut r = [[0.0; 4]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let (i1, i2, j1, j2) = ((j + 1) % 3, (j + 2) % 3, (i + 1) % 3, (i + 2) % 3);
            r[i][j] = (a(i1, j1) * a(i2, j2) - a(i1, j2) * a(i2, j1)) / det;
        }
        r[i][3] = -(0..3).map(|j| r[i][j] * m[j][3]).sum::<f64>();
    }
    Some(r)
}

/// What the person reads when a colour or brush edit is refused, from the worker's answer.
pub fn refusal(reply: &str) -> String {
    let why = syntax::parse_value(reply).ok().and_then(|v| v.field("error").and_then(|f| f.value.string()).map(str::to_string));
    format!("Not painted: {}", why.as_deref().unwrap_or(reply))
}

/// The strokes file beside an object script for what the brush paints (`vase.cad.splash` ->
/// `vase.strokes`, and for the support channels `vase.block.strokes`, `vase.enforce.strokes`).
pub fn strokes_file_of(script: &str, target: PaintTarget) -> String {
    let stem = script.rsplit('/').next().unwrap_or(script);
    let stem = stem.strip_suffix(&format!(".{}", fab_model::program::SCRIPT_EXTENSION)).unwrap_or(stem);
    let kind = match target {
        PaintTarget::Color => "",
        PaintTarget::SupportBlock => ".block",
        PaintTarget::SupportEnforce => ".enforce",
    };
    format!("{stem}{kind}.{}", fab_model::program::STROKES_EXTENSION)
}

/// The `Mix{..}` a Pattern fill writes, as the guide's examples read: `own` where the pattern's
/// field is 0, `paint` where it is 1. `span`: the part's height range in its model frame (mm),
/// which a ramp climbs.
pub fn pattern_mix(p: &PaintPattern, own: &str, paint: &str, span: (f64, f64)) -> String {
    let n = |v: f64| format!("{}", (v * 100.0).round() / 100.0);
    let (s, seed) = (n(p.scale), p.seed);
    let fn_of = |body: String| format!("fn(p) {{ {body} }}");
    let field = match p.kind {
        // grown on the part's skin (`Turing{..}`), not a field of the point
        PatternKind::Spots => format!("Turing{{preset: @spots scale: {s}mm seed: {seed}}}"),
        PatternKind::Stripes => format!("Turing{{preset: @stripes scale: {s}mm seed: {seed}}}"),
        PatternKind::Cells => fn_of(format!("noise.cell_id(p / {s}mm, {seed})")),
        PatternKind::Noise => fn_of(format!("0.5 + 0.5 * noise.fbm(p / {s}mm, {seed}, 3)")),
        PatternKind::Marble => fn_of(format!("noise.bands(p.x / {s}mm + 2 * noise.fbm(p / {}mm, {seed}, 4))", n(p.scale * 3.0))),
        PatternKind::Bands => fn_of(format!("noise.bands(p.y / {s}mm + 0.4 * noise.fbm(p / {s}mm, {seed}, 2))")),
        PatternKind::Ramp => {
            let height = n((span.1 - span.0).max(0.01));
            fn_of(match n(span.0).as_str() {
                "0" | "-0" => format!("p.y / {height}mm"),
                foot if span.0 > 0.0 => format!("(p.y - {foot}mm) / {height}mm"),
                _ => format!("(p.y + {}mm) / {height}mm", n(-span.0)),
            })
        }
    };
    let mut out = format!("Mix{{materials: [{own} {paint}] field: {field}");
    if p.sharp > 0.0 {
        out += &format!(" sharp: {}", n(p.sharp));
    }
    if p.balance != 0.0 {
        out += &format!(" balance: {}", n(p.balance));
    }
    out + "}"
}

/// The statement a script reads `region` with for `target`, without its material.
fn support_statement(target: PaintTarget, region: &str) -> Option<String> {
    match target {
        PaintTarget::Color => None,
        PaintTarget::SupportBlock => Some(format!("m.support_block({region})\n")),
        PaintTarget::SupportEnforce => Some(format!("m.support_enforce({region})\n")),
    }
}

pub fn edits(c: &Compiled, ev: &Evaluated, action: &PartAction, frame: Option<&[[f64; 4]; 3]>) -> Result<Vec<Change>, String> {
    match action {
        PartAction::SetPaintColor { object, rgb, color } => paint_as(c, ev, object, std::slice::from_ref(rgb), color, None),
        PartAction::AssignTray { objects, color, printer, side, tray, paint } if !paint.is_empty() => {
            let object = objects.first().ok_or("No painted part")?;
            let (name, def) = crate::plate_edit::tray_color(ev, color, printer, side, tray);
            paint_as(c, ev, object, paint, &name, Some(def))
        }
        PartAction::PaintStroke { object, rgb, color, erase, radius, points, target } => {
            // A stroke is one record of the object's strokes file (`fab_model::program`), read
            // by its script with `m.strokes`; paint never enters the part's shape, so every part
            // type takes it. Its colour value prints as `color`: the placement pairs the two.
            if !ev.plate.placed_parts().any(|p| p.object == *object) {
                return Err("The painted part is no longer placed".into());
            }
            if points.is_empty() || !radius.is_finite() || *radius <= 0.0 || !rgb.iter().all(|v| v.is_finite()) || !points.iter().flatten().all(|v| v.is_finite()) {
                return Err("The paint stroke has no valid brush points".into());
            }
            let (inst, _) = c.part(object).ok_or("The painted solid no longer exists")?;
            let frame = frame.ok_or("The painted part has no model frame")?;
            let inv = inverse(frame).ok_or("The painted part has a singular model frame")?;
            let scale = (0..3).map(|i| frame[i][0].powi(2)).sum::<f64>().sqrt();
            let points: Vec<[f64; 3]> = points.iter().map(|p| std::array::from_fn(|i| inv[i][0] * p[0] + inv[i][1] * p[1] + inv[i][2] * p[2] + inv[i][3])).collect();
            let file = inst.script.file.clone();
            // A support channel's strokes are a file of their own, read by its support statement.
            let strokes_file = strokes_file_of(&file, *target);
            let mut edits = vec![Change::Stroke { file: strokes_file.clone(), op: fab_paint_field::StrokeOp::Erase, rgb: (!erase).then_some(*rgb), radius: radius / scale, strength: 1.0, points, plane: None, finish: None }];
            if let (false, Some(name), PaintTarget::Color) = (*erase, color, target) {
                edits.extend(paint_as(c, ev, object, std::slice::from_ref(rgb), name, None)?);
            }
            // The object script reads its strokes file once.
            if !fab_model::program::strokes_files(inst.script.source()).contains(&strokes_file) {
                let src = inst.script.source();
                let quoted = format!("\"{strokes_file}\"");
                let line = support_statement(*target, &quoted).unwrap_or_else(|| format!("m.strokes({quoted})\n"));
                edits.push(Change::Script { file, edit: Edit::Splice { range: src.len()..src.len(), text: format!("{}{line}", if src.ends_with('\n') { "" } else { "\n" }) } });
            }
            Ok(edits)
        }
        PartAction::SetClayPitch { object, pitch_mm } => {
            if !pitch_mm.is_finite() || *pitch_mm <= 0.0 {
                return Err("The clay pitch is no length".into());
            }
            let (inst, _) = c.part(object).ok_or("The sculpted solid no longer exists")?;
            Ok(vec![Change::ClayPitch { file: strokes_file_of(&inst.script.file, PaintTarget::Color), pitch_mm: *pitch_mm }])
        }
        PartAction::SculptStroke { object, op, radius, strength, points, plane, rgb, color, finish } => {
            // Brush points, radius and the press plane are already in the model frame.
            let i = ev.plate.placed_parts().position(|p| p.object == *object).ok_or("The sculpted part is no longer placed")?;
            if op.is_paint() {
                return Err("Not a sculpt brush".into());
            }
            if rgb.is_some_and(|c| !c.iter().all(|v| v.is_finite())) {
                return Err("The sculpt stroke has no valid colour".into());
            }
            let spray = matches!(op, fab_paint_field::StrokeOp::Spraypaint { .. });
            if spray && rgb.is_none() {
                return Err("Spraypaint requires a colour".into());
            }
            let stroke_rgb = if spray || op.takes_color() { *rgb } else { None };
            // A finish goes with the clay a stroke colours: a brush that takes none drops it.
            let stroke_finish = finish.filter(|_| op.takes_finish());
            if points.is_empty() || !radius.is_finite() || *radius <= 0.0 || !strength.is_finite() || !points.iter().flatten().all(|v| v.is_finite()) {
                return Err("The sculpt stroke has no valid brush points".into());
            }
            let (inst, solid) = c.part(object).ok_or("The sculpted solid no longer exists")?;
            let file = inst.script.file.clone();
            let strokes_file = strokes_file_of(&file, PaintTarget::Color);
            let mut edits = vec![Change::Stroke { file: strokes_file.clone(), op: *op, rgb: stroke_rgb, radius: *radius, strength: *strength, points: points.clone(), plane: *plane, finish: stroke_finish }];
            if let (Some(rgb), Some(name)) = (stroke_rgb, color) {
                edits.extend(paint_as(c, ev, object, std::slice::from_ref(&rgb), name, None)?);
            }
            // A sculpt never moves its part: the plate arranges a free object by its box, which
            // a stroke can grow, so a free object is pinned where it is (its model origin's place
            // on the bed) in the same step.
            if inst.placed.iter().any(|p| p.solid == solid && p.at.is_none()) {
                let m = ev.placed_field(i).map(|f| f.to_printer).or_else(|| frame.copied()).ok_or("The sculpted part has no model frame")?;
                edits.extend(Change::place(c, object, PlaceArg::At(Some([m[0][3], m[1][3]]))));
            }
            if !fab_model::program::strokes_files(inst.script.source()).contains(&strokes_file) {
                let src = inst.script.source();
                edits.push(Change::Script { file, edit: Edit::Splice { range: src.len()..src.len(), text: format!("{}m.strokes(\"{strokes_file}\")\n", if src.ends_with('\n') { "" } else { "\n" }) } });
            }
            Ok(edits)
        }
        PartAction::PaintFill { object, features, rgb, color, target } => {
            // One m.fill per feature (the whole part: the object's own solid), appended to its
            // script in one batch: one undo step.
            let (inst, solid) = c.part(object).ok_or("The part is no longer on the plate")?;
            let whole = &inst.script.program.solids[solid];
            if features.is_empty() || !rgb.iter().all(|v| v.is_finite()) {
                return Err("Nothing to fill".into());
            }
            let mat = material(rgb, color.as_deref());
            let mut text = String::new();
            for f in features {
                let name = match f {
                    Some(name) => name.clone(),
                    None if whole.named && !whole.id.is_empty() => whole.id.clone(),
                    None => return Err("This part's solid has no name to fill by: give it a let".into()),
                };
                text.push_str(&support_statement(*target, &name).unwrap_or_else(|| format!("m.fill({name}, {mat})\n")));
            }
            let src = inst.script.source();
            if !src.ends_with('\n') {
                text.insert(0, '\n');
            }
            Ok(vec![Change::Script { file: inst.script.file.clone(), edit: Edit::Splice { range: src.len()..src.len(), text } }])
        }
        PartAction::PaintPattern { object, own, own_color, rgb, color, pattern } => {
            // One m.fill of the whole part by the pattern's field, appended to its script: the
            // part's own colour where the field is 0, the paint colour where it is 1.
            let (inst, solid) = c.part(object).ok_or("The part is no longer on the plate")?;
            let whole = &inst.script.program.solids[solid];
            if !whole.named || whole.id.is_empty() {
                return Err("This part's solid has no name to fill by: give it a let".into());
            }
            if !rgb.iter().chain(own).all(|v| v.is_finite()) {
                return Err("Nothing to fill".into());
            }
            // a ramp climbs the part's height in its model frame
            let span = if pattern.kind == PatternKind::Ramp {
                let inv = inverse(frame.ok_or("The part has no model frame")?).ok_or("The part has a singular model frame")?;
                let b = ev.plate.parts.iter().find(|p| p.object == *object).ok_or("The part is no longer on the plate")?.bounds();
                let ys: Vec<f64> = (0..8).map(|k| {
                    let q = [if k & 1 == 0 { b.min[0] } else { b.max[0] }, if k & 2 == 0 { b.min[1] } else { b.max[1] }, if k & 4 == 0 { b.min[2] } else { b.max[2] }];
                    inv[1][0] * q[0] + inv[1][1] * q[1] + inv[1][2] * q[2] + inv[1][3]
                }).collect();
                (ys.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(f64::NEG_INFINITY, f64::max))
            } else {
                (0.0, 0.0)
            };
            let mix = pattern_mix(pattern, &material(own, own_color.as_deref()), &material(rgb, color.as_deref()), span);
            let src = inst.script.source();
            let text = format!("{}m.fill({}, {mix})\n", if src.ends_with('\n') { "" } else { "\n" }, whole.id);
            Ok(vec![Change::Script { file: inst.script.file.clone(), edit: Edit::Splice { range: src.len()..src.len(), text } }])
        }
        PartAction::PaintFlood { object, seed, angle, rgb, color, target } => {
            // One m.fill of a smooth-region flood, the seed in the model frame, appended to the
            // object's script: it is recomputed on the part's surface at every build.
            if !seed.iter().all(|v| v.is_finite()) || !angle.is_finite() || !rgb.iter().all(|v| v.is_finite()) {
                return Err("The smooth fill has no valid seed".into());
            }
            let (inst, _) = c.part(object).ok_or("The part is no longer on the plate")?;
            let frame = frame.ok_or("The part has no model frame")?;
            let inv = inverse(frame).ok_or("The part has a singular model frame")?;
            let q: [f64; 3] = std::array::from_fn(|i| inv[i][0] * seed[0] + inv[i][1] * seed[1] + inv[i][2] * seed[2] + inv[i][3]);
            let src = inst.script.source();
            let flood = format!("Flood{{seed: {} angle: {}deg}}", text(&mm3(q.map(|v| (v * 100.0).round() / 100.0))), angle.clamp(1.0, 180.0).round());
            let line = support_statement(*target, &flood).unwrap_or_else(|| format!("m.fill({flood}, {})\n", material(rgb, color.as_deref())));
            let text = format!("{}{line}", if src.ends_with('\n') { "" } else { "\n" });
            Ok(vec![Change::Script { file: inst.script.file.clone(), edit: Edit::Splice { range: src.len()..src.len(), text } }])
        }
        PartAction::Study { object, edit } => crate::study_edit::edits(c, object, edit, frame),
        // the bytes it takes out are those of the program the worker applies it to
        PartAction::ResetAreaSetting { key } => Ok(vec![fab_model::params::reset_region_setting(c, key)?]),
        _ => Err("Not a colour or paint edit".into()),
    }
}

#[cfg(test)]
#[path = "paint_edit_tests.rs"]
mod tests;
