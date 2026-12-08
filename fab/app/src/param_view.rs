//! The model's parameter model ([`fab_model::params`]) as the shell's view of it
//! ([`fab::params`]): handles and object boxes taken from the model frame through each part's
//! model-to-plate transform into printer millimetres on the plate, where the view, the
//! headset and the panel work.

use fab::params::{ObjectBox, ParamHandle, ParamKind, ParamValue, ParamView, PartParamsView, Wire};
use fab_model::eval::{Evaluated, ExactMeasure, ObjectInfo};
use fab_model::params::{xf_point, Anchor, Kind, PValue, PartParams};
use std::sync::Arc;

pub fn kind(k: Kind) -> ParamKind {
    match k {
        Kind::Length => ParamKind::Length,
        Kind::Radius => ParamKind::Radius,
        Kind::Diameter => ParamKind::Diameter,
        Kind::Angle => ParamKind::Angle,
        Kind::Count => ParamKind::Count,
        Kind::Number => ParamKind::Number,
        Kind::Ratio => ParamKind::Ratio,
        Kind::Bool => ParamKind::Bool,
        Kind::Choice => ParamKind::Choice,
        Kind::Point => ParamKind::Point,
        Kind::Profile => ParamKind::Profile,
        Kind::Seed => ParamKind::Seed,
        Kind::Growth => ParamKind::Growth,
    }
}

pub fn value(v: &PValue) -> ParamValue {
    match v {
        PValue::Num(x) => ParamValue::Num(*x),
        PValue::Bool(b) => ParamValue::Bool(*b),
        PValue::Choice(i) => ParamValue::Choice(*i),
        PValue::Point(c) => ParamValue::Point(c.clone()),
        PValue::Profile(p) => ParamValue::Profile(p.clone()),
    }
}

pub fn model_value(v: &ParamValue) -> PValue {
    match v {
        ParamValue::Num(x) => PValue::Num(*x),
        ParamValue::Bool(b) => PValue::Bool(*b),
        ParamValue::Choice(i) => PValue::Choice(*i),
        ParamValue::Point(c) => PValue::Point(c.clone()),
        ParamValue::Profile(p) => PValue::Profile(p.clone()),
    }
}

fn handle(a: &Anchor) -> ParamHandle {
    match a.clone() {
        Anchor::Linear { from, to, rate, .. } => ParamHandle::Linear { from, to, rate },
        Anchor::Radius { center, axis, radius, rate } => ParamHandle::Radius { center, axis, radius, rate },
        Anchor::Angle { center, axis, from, radius, angle, rate } => ParamHandle::Angle { center, axis, from, radius, angle, rate },
        Anchor::Point { at, axes } => ParamHandle::Point { at, axes },
        Anchor::Profile { origin, u, v, points } => ParamHandle::Profile { origin, u, v, points },
        Anchor::Count { at, axis } => ParamHandle::Count { at, axis },
    }
}

/// The density an exact body's readout weighs it at.
const PLA_G_PER_CM3: f64 = 1.24;
const MEASURING: &str = "Exact: measuring…";

fn measured_line(measure: &ExactMeasure) -> Option<String> {
    measure.known().map(|result| match result {
        Ok(m) => {
            let cm3 = m.volume / 1000.0;
            format!("Exact: {cm3:.2} cm³ · {:.2} cm² · {:.1} g in PLA · {} faces", m.area / 100.0, cm3 * PLA_G_PER_CM3, m.faces)
        }
        Err(why) => format!("Exact: {why}"),
    })
}

/// Finish a pending line from the displayed build. A preview can have different parameters
/// in the same slot, so only update it when it still shares the committed view.
pub fn refresh_measure(info: &ObjectInfo, ev: &Evaluated, parts: &mut [Arc<PartParamsView>], shown: &mut [Arc<PartParamsView>]) -> bool {
    let Some(measure) = &info.exact else { return false };
    let Some(i) = info.part.or_else(|| ev.plate.excluded.iter().position(|p| p.part.object == info.name).map(|i| ev.plate.parts.len() + i)) else { return false };
    let Some(part) = parts.get_mut(i).filter(|p| p.object == info.name && p.readout == MEASURING) else { return false };
    let Some(line) = measured_line(measure) else { return false };
    let showing = shown.get_mut(i).filter(|s| Arc::ptr_eq(s, part));
    Arc::make_mut(part).readout = line;
    if let Some(s) = showing {
        *s = part.clone();
        return true;
    }
    false
}

/// One view per plate part, same order.
pub fn views(model: &[PartParams], ev: &Evaluated) -> Vec<Arc<PartParamsView>> {
    let mut out = vec![Arc::new(PartParamsView::default()); ev.plate.parts.len() + ev.plate.excluded.len()];
    for pp in model {
        let Some(m) = ev.placed_frame(pp.part) else { continue };
        let m: &[[f64; 4]] = &m[..];
        let boxes: Vec<ObjectBox> = pp
            .objects
            .iter()
            .filter_map(|o| {
                let info = ev.objects.iter().find(|i| &i.name == o)?;
                let (lo, hi) = info.bounds?;
                let (mut min, mut max) = ([f64::MAX; 3], [f64::MIN; 3]);
                for c in 0..8 {
                    let p = [if c & 1 == 0 { lo[0] } else { hi[0] }, if c & 2 == 0 { lo[1] } else { hi[1] }, if c & 4 == 0 { lo[2] } else { hi[2] }];
                    let q = xf_point(m, p);
                    for k in 0..3 {
                        min[k] = min[k].min(q[k]);
                        max[k] = max[k].max(q[k]);
                    }
                }
                // Align the feature's 3 local placement axes (`scale[0..3]`) in plate space with
                // display Red (+X), Green (+Y), Blue (+Z) so per-axis scale handles match the move
                // arrows and map cleanly back to the corresponding local `scale` component.
                let mut local_cols = [[0.0_f64; 3]; 3];
                for j in 0..3 {
                    let v = [
                        m[0][0] * info.world[0][j] + m[0][1] * info.world[1][j] + m[0][2] * info.world[2][j],
                        m[1][0] * info.world[0][j] + m[1][1] * info.world[1][j] + m[1][2] * info.world[2][j],
                        m[2][0] * info.world[0][j] + m[2][1] * info.world[1][j] + m[2][2] * info.world[2][j],
                    ];
                    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    local_cols[j] = if len > 1e-9 {
                        [v[0] / len, v[1] / len, v[2] / len]
                    } else {
                        [if j == 0 { 1.0 } else { 0.0 }, if j == 1 { 1.0 } else { 0.0 }, if j == 2 { 1.0 } else { 0.0 }]
                    };
                }
                let mut used = [false; 3];
                let mut axes = [[0.0_f32; 3]; 3];
                let mut scale_map = [0u8; 3];
                for display_k in 0..3 {
                    let best_j = (0..3)
                        .filter(|&j| !used[j])
                        .max_by(|&a, &b| local_cols[a][display_k].abs().total_cmp(&local_cols[b][display_k].abs()))
                        .unwrap_or(display_k);
                    used[best_j] = true;
                    let sign = if local_cols[best_j][display_k] < 0.0 { -1.0 } else { 1.0 };
                    for r in 0..3 {
                        axes[r][display_k] = (local_cols[best_j][r] * sign) as f32;
                    }
                    scale_map[display_k] = best_j as u8;
                }
                Some(ObjectBox {
                    object: o.clone(),
                    min,
                    max,
                    origin: xf_point(m, [info.world[0][3], info.world[1][3], info.world[2][3]]),
                    axes,
                    scale_map,
                })
            })
            .collect();
        let dropped = ev.placed_handles(pp.part).is_some_and(|h| h.drop);
        let part_min_z = ev.placed_part(pp.part).bounds().min[2];
        let is_settings_solid = |obj: &str| {
            let prefix = format!("{obj}#");
            pp.params.iter().any(|q| q.key.starts_with(&prefix) && fab_model::params::region_setting(&q.key).is_some())
        };
        let touches_floor = |o: &str| {
            !is_settings_solid(o)
                && (pp.objects.len() == 1
                    || boxes.iter().any(|b| b.object == o && (b.min[2] - part_min_z).abs() <= 0.1))
        };
        let params = pp
            .params
            .iter()
            .map(|p| {
                let drop_floor = dropped && p.objects.iter().any(|o| touches_floor(o));
                ParamView {
                    key: p.key.clone(),
                    label: p.label.clone(),
                    group: p.group.clone(),
                    kind: kind(p.kind),
                    unit: p.unit.clone(),
                    value: value(&p.value),
                    formula: p.formula.clone(),
                    links: fab_model::params::can_link(p),
                    min: p.min,
                    max: p.max,
                    limits: p.limits,
                    step: p.step,
                    choices: p.choices.iter().map(|(l, _)| l.clone()).collect(),
                    declared: p.declared,
                    derived: p.derived,
                    detail: p.detail,
                    hint: p.hint.clone(),
                    objects: p.objects.clone(),
                    handle: p.anchor.as_ref().map(|a| handle(&a.transformed_on_plate(m, drop_floor))),
                    site: Some(p.site.clone()),
                    setting: fab_model::params::region_setting(&p.key),
                }
            })
            .collect();
        if let Some(slot) = out.get_mut(pp.part) {
            let exact = ev.objects.iter().find(|i| i.name == pp.object).and_then(|i| i.exact.as_ref());
            let readout = exact.map_or_else(String::new, |m| measured_line(m).unwrap_or_else(|| MEASURING.to_string()));
            let wires = pp.wires.iter().map(|w| Wire { object: w.object.clone(), points: w.points.iter().map(|q| xf_point(m, *q)).collect(), edges: w.edges.clone(), keys: w.keys.clone() }).collect();
            *slot = Arc::new(PartParamsView { object: pp.object.clone(), readout, params, boxes, wires });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_model::eval::Evaluator;
    use fab_model::params as model_params;
    use fab_model::{Change, FabModel, Modelling, PlaceArg};
    use fab_plate::machine::Machine;

    fn eval_box(drop: bool, height_mm: f64) -> Vec<Arc<PartParamsView>> {
        let src = format!(
            "{}let box1 = m.box({{size: [30mm {}mm 30mm] radius: 1mm}})\nobject(box1)\n",
            fab_model::program::EMPTY,
            height_mm
        );
        let mut model = FabModel::with_script("box1", "box1.splash", &src);
        let mut ev_engine = Evaluator::new(Machine::dual_nozzle_350(), Modelling::Exact);
        let (compiled, ev) = if drop {
            model.evaluate(&mut ev_engine, None).expect("eval dropped box")
        } else {
            let head = model.head();
            let changes = vec![
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Drop(false) },
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Z(40.0) },
            ];
            let (_, Some((c, ev))) = model.apply(&mut ev_engine, "float", head, &changes, None).expect("eval floating box") else {
                panic!("floating box evaluated to no plate");
            };
            (c, ev)
        };
        let pp = model_params::model(&compiled, &ev);
        views(&pp, &ev)
    }

    #[test]
    fn dropped_box_primitive_height_handle_matches_actual_top_face_displacement() {
        let v30 = eval_box(true, 30.0);
        let v45 = eval_box(true, 45.0);
        let h30 = v30[0].param("box1/box1.size.1").expect("height param");
        let h45 = v45[0].param("box1/box1.size.1").expect("height param after resize");
        let w30 = v30[0].param("box1/box1.size.0").expect("width param");

        let Some(ParamHandle::Linear { to: to30, rate: rate30, .. }) = h30.handle else { panic!("expected linear height handle") };
        let Some(ParamHandle::Linear { to: to45, .. }) = h45.handle else { panic!("expected linear height handle") };
        let Some(ParamHandle::Linear { rate: w_rate, .. }) = w30.handle else { panic!("expected linear width handle") };

        assert!((rate30 - 1.0).abs() < 1e-6, "dropped box height handle rate must be 1.0, got {rate30}");
        assert!(((to45[2] - to30[2]) - 15.0 * rate30).abs() < 1e-3, "predicted tip shift must match rebuilt top face: from {} to {} with rate {rate30}", to30[2], to45[2]);
        assert!((w_rate - 0.5).abs() < 1e-6, "horizontal box width handle rate stays 0.5, got {w_rate}");

        // A floating (`drop: false`) box expands symmetrically around its fixed Z origin (`rate = 0.5`).
        let f30 = eval_box(false, 30.0);
        let f45 = eval_box(false, 45.0);
        let Some(ParamHandle::Linear { to: fto30, rate: frate30, .. }) = f30[0].param("box1/box1.size.1").unwrap().handle else { panic!() };
        let Some(ParamHandle::Linear { to: fto45, .. }) = f45[0].param("box1/box1.size.1").unwrap().handle else { panic!() };
        assert!((frate30 - 0.5).abs() < 1e-6, "floating box height handle rate stays 0.5, got {frate30}");
        assert!(((fto45[2] - fto30[2]) - 15.0 * frate30).abs() < 1e-3, "floating box top face moves 0.5 * dH: from {} to {}", fto30[2], fto45[2]);
    }
}
