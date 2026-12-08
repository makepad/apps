//! Hardware-accelerated live drag preview for additive subobjects of unioned / composed parts,
//! plus instant UI-thread rigid ghost transforms for subtractive cutters.
//!
//! When a user focuses or drags a subobject (`instance/op1`) inside a unioned part
//! (`instance/merge1`, `m.brep.union(...)`, `m.union(...)`, including trailing or nested seam
//! bevels/chamfers), the model worker pre-splits the part into a stationary sibling mesh and a
//! moving subobject mesh without running any B-rep boolean or seam fillet. Live movement then
//! runs purely via `SceneState::set_nudge` on the GPU `ElementLut` at full display refresh rate,
//! and the exact B-rep union + seam bevel is computed once on commit.

use fab::model::Scene;
use fab::params::{GhostBody, GhostView, ParamValue};
use fab_model::eval::{Evaluated, SubobjectSplit};
use fab_model::program::{Compiled, split_id};
use fab_model::Head;
use std::sync::Arc;

const IDENTITY3: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// Which placement field of a subobject a parameter key edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementField {
    At,
    AtAxis(usize),
    Rotate,
    RotateAxis(usize),
    Scale,
    ScaleAxis(usize),
}

/// Parse a placement parameter key (`instance/solid.at`, `instance/solid.at.0`,
/// `instance/solid.rotate.2`, `instance/solid.scale`, etc.) into `(feature_id, field)`.
pub fn parse_placement_key(key: &str) -> Option<(String, PlacementField)> {
    let (inst, rest) = key.split_once('/')?;
    if inst.is_empty() || rest.is_empty() {
        return None;
    }
    const SUFFIXES: [(&str, PlacementField); 12] = [
        (".at.0", PlacementField::AtAxis(0)),
        (".at.1", PlacementField::AtAxis(1)),
        (".at.2", PlacementField::AtAxis(2)),
        (".at", PlacementField::At),
        (".rotate.0", PlacementField::RotateAxis(0)),
        (".rotate.1", PlacementField::RotateAxis(1)),
        (".rotate.2", PlacementField::RotateAxis(2)),
        (".rotate", PlacementField::Rotate),
        (".scale.0", PlacementField::ScaleAxis(0)),
        (".scale.1", PlacementField::ScaleAxis(1)),
        (".scale.2", PlacementField::ScaleAxis(2)),
        (".scale", PlacementField::Scale),
    ];
    for (suffix, field) in SUFFIXES {
        if let Some(solid) = rest.strip_suffix(suffix) {
            if !solid.is_empty() {
                return Some((format!("{inst}/{solid}"), field));
            }
        }
    }
    None
}

/// Apply a live parameter value to a solid's committed `(at_mm, rotate_deg, scale)` placement.
pub fn apply_placement_value(
    own: ([f64; 3], [f64; 3], [f64; 3]),
    field: PlacementField,
    val: &ParamValue,
) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let (mut at, mut rot, mut scale) = own;
    match field {
        PlacementField::At => {
            let ParamValue::Point(p) = val else { return None };
            if p.len() != 3 || !p.iter().all(|v| v.is_finite()) {
                return None;
            }
            at = [p[0], p[1], p[2]];
        }
        PlacementField::AtAxis(k) if k < 3 => {
            let ParamValue::Num(v) = val else { return None };
            if !v.is_finite() {
                return None;
            }
            at[k] = *v;
        }
        PlacementField::Rotate => {
            let ParamValue::Point(p) = val else { return None };
            if p.len() != 3 || !p.iter().all(|v| v.is_finite()) {
                return None;
            }
            rot = [p[0], p[1], p[2]];
        }
        PlacementField::RotateAxis(k) if k < 3 => {
            let ParamValue::Num(v) = val else { return None };
            if !v.is_finite() {
                return None;
            }
            rot[k] = *v;
        }
        PlacementField::Scale => match val {
            ParamValue::Num(v) if v.is_finite() && v.abs() > 1e-6 => scale = [*v; 3],
            ParamValue::Point(p) if p.len() == 3 && p.iter().all(|v| v.is_finite() && v.abs() > 1e-6) => {
                scale = [p[0], p[1], p[2]];
            }
            _ => return None,
        },
        PlacementField::ScaleAxis(k) if k < 3 => {
            let ParamValue::Num(v) = val else { return None };
            if !v.is_finite() || v.abs() <= 1e-6 {
                return None;
            }
            scale[k] = *v;
        }
        _ => return None,
    }
    Some((at, rot, scale))
}

/// Fast UI-thread check (O(nodes), zero meshing) for whether `feature` is a pure-additive
/// subobject of `object` eligible for GPU-nudged split dragging.
pub fn can_union_split(c: &Compiled, ev: &Evaluated, object: &str, feature: &str) -> bool {
    fab_model::eval::Evaluator::can_subobject_union_split(c, ev, object, feature)
}

/// Pre-built static/moving split scene ready for instant GPU nudging.
pub struct PreparedSplit {
    pub head: Head,
    pub object: String,
    pub feature: String,
    pub sub_name: String,
    pub split: Arc<SubobjectSplit>,
    pub scene: Arc<Scene>,
}

/// A GPU-nudged subobject drag currently shown on the viewport (and held across commit until
/// the exact rebuild arrives, avoiding any snap-back flicker).
pub struct ActiveSubobjectDrag {
    pub object: String,
    pub feature: String,
    pub sub_name: String,
    pub split: Arc<SubobjectSplit>,
    pub last_pose: [[f32; 4]; 3],
    pub settling_job: Option<u64>,
}

/// Latest drag value queued while an on-demand `SubobjectSplit` preparation is still in flight.
pub struct WaitingSubobjectDrag {
    pub object: String,
    pub feature: String,
    pub key: String,
    pub field: PlacementField,
    pub value: ParamValue,
    /// Optional full `(at, rotate, scale)` target when a pivot-preserving transform modifies
    /// both `rotate`/`scale` and a compensating `at` simultaneously.
    pub full_place: Option<([f64; 3], [f64; 3], [f64; 3])>,
    /// Pre-built multi-field script changes for fallback model-worker preview if split is rejected.
    pub changes: Option<Vec<fab_model::Change>>,
}

/// Committed rest-pose cutter ghost cached so subtractive cutter drags transform rigidly on the
/// UI thread at full refresh rate without waiting on `GhostWorker`.
pub struct CutterGhostBase {
    pub head: Head,
    pub object: String,
    pub feature: String,
    pub plate_frame: [[f64; 4]; 3],
    pub own_place: ([f64; 3], [f64; 3], [f64; 3]),
    pub ghost: Arc<GhostView>,
}

/// Capture a committed single-body cutter ghost as a rigid-transform base if eligible.
pub fn capture_cutter_ghost(
    head: Head,
    c: &Compiled,
    ev: &Evaluated,
    object: &str,
    feature: &str,
    ghost: &Arc<GhostView>,
) -> Option<CutterGhostBase> {
    if ghost.fade_from.is_some() || ghost.bodies.len() != 1 || ghost.key != feature {
        return None;
    }
    let (obj_inst, obj_solid) = split_id(object)?;
    let (feat_inst, feat_solid) = split_id(feature)?;
    if obj_inst != feat_inst || obj_solid == feat_solid {
        return None;
    }
    let inst = c.instance(obj_inst)?;
    if c.instances.iter().filter(|i| i.script.file == inst.script.file).count() != 1 {
        return None;
    }
    let p = &inst.script.program;
    let feat_idx = p.solids.iter().position(|s| s.id == feat_solid)?;
    if p.solids[feat_idx].parent.is_some() {
        return None;
    }
    let part_idx = ev.plate.placed_parts().position(|pt| pt.object == object)?;
    let plate_frame = *ev.placed_frame(part_idx)?;
    let own_place = fab_model::eval::own_placement(p, feat_idx).unwrap_or(([0.0; 3], [0.0; 3], [1.0; 3]));
    Some(CutterGhostBase {
        head,
        object: object.to_string(),
        feature: feature.to_string(),
        plate_frame,
        own_place,
        ghost: ghost.clone(),
    })
}

/// Rigidly / affinely transform a committed cutter ghost on the UI thread (plate mm) to an
/// explicit `(at_mm, rotate_deg, scale)` target placement.
pub fn transform_ghost_to(
    base: &CutterGhostBase,
    key: &str,
    to: ([f64; 3], [f64; 3], [f64; 3]),
) -> Option<Arc<GhostView>> {
    let delta = fab_model::eval::placement_delta_mm(&base.plate_frame, &IDENTITY3, base.own_place, to)?;
    let det = delta[0][0] * (delta[1][1] * delta[2][2] - delta[1][2] * delta[2][1])
        - delta[0][1] * (delta[1][0] * delta[2][2] - delta[1][2] * delta[2][0])
        + delta[0][2] * (delta[1][0] * delta[2][1] - delta[1][1] * delta[2][0]);
    let flip = det < 0.0;
    let bodies = base.ghost.bodies.iter().map(|b| {
        let positions = b.positions.iter().map(|p| [
            delta[0][0] * p[0] + delta[0][1] * p[1] + delta[0][2] * p[2] + delta[0][3],
            delta[1][0] * p[0] + delta[1][1] * p[1] + delta[1][2] * p[2] + delta[1][3],
            delta[2][0] * p[0] + delta[2][1] * p[1] + delta[2][2] * p[2] + delta[2][3],
        ]).collect();
        let triangles = if flip {
            b.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect()
        } else {
            b.triangles.clone()
        };
        GhostBody {
            subtract: b.subtract,
            positions,
            triangles,
            edges: b.edges.clone(),
        }
    }).collect();
    Some(Arc::new(GhostView {
        key: key.to_string(),
        bodies,
        fade_from: None,
    }))
}

/// Rigidly / affinely transform a committed cutter ghost on the UI thread (plate mm).
pub fn transform_ghost(
    base: &CutterGhostBase,
    key: &str,
    field: PlacementField,
    val: &ParamValue,
) -> Option<Arc<GhostView>> {
    let to = apply_placement_value(base.own_place, field, val)?;
    transform_ghost_to(base, key, to)
}

#[derive(Default)]
pub struct SubobjectDragState {
    pub prepared: Option<PreparedSplit>,
    pub pending_req: Option<(u64, Head, String, String)>,
    pub waiting: Option<WaitingSubobjectDrag>,
    pub active: Option<ActiveSubobjectDrag>,
    pub ghost_base: Option<CutterGhostBase>,
    pub unsplittable: Option<(Head, String, String)>,
}

impl SubobjectDragState {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn prepared_for(&self, head: Head, object: &str, feature: &str) -> Option<&PreparedSplit> {
        self.prepared.as_ref().filter(|p| p.head == head && p.object == object && p.feature == feature)
    }

    pub fn pending_for(&self, head: Head, object: &str, feature: &str) -> Option<u64> {
        self.pending_req
            .as_ref()
            .filter(|(_, h, o, f)| *h == head && o == object && f == feature)
            .map(|(gen, ..)| *gen)
    }

    pub fn is_unsplittable(&self, head: Head, object: &str, feature: &str) -> bool {
        self.unsplittable.as_ref().is_some_and(|(h, o, f)| *h == head && o == object && f == feature)
    }

    pub fn clear_all(&mut self) {
        self.prepared = None;
        self.pending_req = None;
        self.waiting = None;
        self.active = None;
        self.ghost_base = None;
        self.unsplittable = None;
    }

    /// Clear caches tied to an older model `Head` (called whenever a committed update arrives).
    pub fn reset_for_new_head(&mut self) {
        self.clear_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_placement_key_forms() {
        assert_eq!(parse_placement_key("merge1/op1.at"), Some(("merge1/op1".into(), PlacementField::At)));
        assert_eq!(parse_placement_key("merge1/op1.at.0"), Some(("merge1/op1".into(), PlacementField::AtAxis(0))));
        assert_eq!(parse_placement_key("merge1/op1.at.1"), Some(("merge1/op1".into(), PlacementField::AtAxis(1))));
        assert_eq!(parse_placement_key("merge1/op1.at.2"), Some(("merge1/op1".into(), PlacementField::AtAxis(2))));
        assert_eq!(parse_placement_key("merge1/op1.rotate"), Some(("merge1/op1".into(), PlacementField::Rotate)));
        assert_eq!(parse_placement_key("merge1/op1.rotate.2"), Some(("merge1/op1".into(), PlacementField::RotateAxis(2))));
        assert_eq!(parse_placement_key("merge1/op1.scale"), Some(("merge1/op1".into(), PlacementField::Scale)));
        assert_eq!(parse_placement_key("merge1/op1.scale.1"), Some(("merge1/op1".into(), PlacementField::ScaleAxis(1))));
        assert_eq!(parse_placement_key("merge1/sub.op1.at.0"), Some(("merge1/sub.op1".into(), PlacementField::AtAxis(0))));
        assert_eq!(parse_placement_key("merge1/op1.size.0"), None);
        assert_eq!(parse_placement_key("merge1/merged_seam"), None);
        assert_eq!(parse_placement_key("no_slash.at"), None);
        assert_eq!(parse_placement_key("merge1/.at"), None);
    }

    #[test]
    fn applies_placement_values_safely() {
        let own = ([1.0, 2.0, 3.0], [0.0, 0.0, 15.0], [1.0, 1.0, 1.0]);
        assert_eq!(
            apply_placement_value(own, PlacementField::At, &ParamValue::Point(vec![10.0, 20.0, 30.0])),
            Some(([10.0, 20.0, 30.0], [0.0, 0.0, 15.0], [1.0, 1.0, 1.0]))
        );
        assert_eq!(
            apply_placement_value(own, PlacementField::AtAxis(1), &ParamValue::Num(9.0)),
            Some(([1.0, 9.0, 3.0], [0.0, 0.0, 15.0], [1.0, 1.0, 1.0]))
        );
        assert_eq!(
            apply_placement_value(own, PlacementField::RotateAxis(2), &ParamValue::Num(90.0)),
            Some(([1.0, 2.0, 3.0], [0.0, 0.0, 90.0], [1.0, 1.0, 1.0]))
        );
        assert_eq!(
            apply_placement_value(own, PlacementField::Scale, &ParamValue::Num(2.0)),
            Some(([1.0, 2.0, 3.0], [0.0, 0.0, 15.0], [2.0, 2.0, 2.0]))
        );
        assert_eq!(apply_placement_value(own, PlacementField::Scale, &ParamValue::Num(0.0)), None);
        assert_eq!(apply_placement_value(own, PlacementField::At, &ParamValue::Num(5.0)), None);
    }

    #[test]
    fn rigid_ghost_transform_matches_translation_rotation_and_reflection() {
        let base = CutterGhostBase {
            head: Head { generation: 0, content: [0; 32] },
            object: "p/body".into(),
            feature: "p/hole".into(),
            plate_frame: [
                [1.0, 0.0, 0.0, 100.0],
                [0.0, 1.0, 0.0, 50.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            own_place: ([10.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            ghost: Arc::new(GhostView {
                key: "p/hole".into(),
                bodies: vec![GhostBody {
                    subtract: true,
                    // Local point (1, 0, 0) at own_place (10, 0, 0) + plate (100, 50, 0) = (111, 50, 0)
                    positions: vec![[111.0, 50.0, 0.0], [110.0, 51.0, 0.0], [110.0, 50.0, 1.0]],
                    triangles: vec![[0, 1, 2]],
                    edges: vec![[0, 1], [1, 2], [2, 0]],
                }],
                fade_from: None,
            }),
        };

        // Translate by +5 mm in X
        let moved = transform_ghost(&base, "p/hole.at", PlacementField::At, &ParamValue::Point(vec![15.0, 0.0, 0.0])).unwrap();
        assert_eq!(moved.key, "p/hole.at");
        assert!((moved.bodies[0].positions[0][0] - 116.0).abs() < 1e-6);
        assert!((moved.bodies[0].positions[0][1] - 50.0).abs() < 1e-6);
        assert_eq!(moved.bodies[0].triangles, vec![[0, 1, 2]]);

        // Rotate +90 deg around Z about hole's own origin (110, 50, 0): (111, 50, 0) -> (110, 51, 0)
        let turned = transform_ghost(&base, "p/hole.rotate", PlacementField::Rotate, &ParamValue::Point(vec![0.0, 0.0, 90.0])).unwrap();
        assert!((turned.bodies[0].positions[0][0] - 110.0).abs() < 1e-6);
        assert!((turned.bodies[0].positions[0][1] - 51.0).abs() < 1e-6);

        // Negative scale flips triangle winding
        let flipped = transform_ghost(&base, "p/hole.scale.0", PlacementField::ScaleAxis(0), &ParamValue::Num(-1.0)).unwrap();
        assert!((flipped.bodies[0].positions[0][0] - 109.0).abs() < 1e-6);
        assert_eq!(flipped.bodies[0].triangles, vec![[0, 2, 1]]);
    }

    #[test]
    fn end_to_end_subobject_split_and_preview_benchmark() {
        use fab_ai::Session;
        use fab_model::Change;
        use fab_plate::machine::Machine;
        use std::time::Instant;

        let header = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\n\n";
        let mut session = Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Fast);
        let mut changes = vec![
            Change::AddInstance {
                file: "a.cad.splash".into(),
                source: Some(format!("{header}let a = m.brep.fillet(m.brep.box({{size: [28mm 20mm 28mm] at: [0mm 10mm 0mm]}}), 2mm)\nobject(a)\n")),
                name: Some("a".into()),
                at: Some([90.0, 90.0]),
            },
            Change::AddInstance {
                file: "b.cad.splash".into(),
                source: Some(format!("{header}let b = m.brep.cylinder({{radius: 10mm height: 24mm at: [0mm 12mm 0mm]}})\nobject(b)\n")),
                name: Some("b".into()),
                at: Some([104.0, 96.0]),
            },
        ];
        // Add 8 sibling parts on the plate to exercise multi-part caching and scene building.
        for i in 0..8 {
            let x = 40.0 + (i % 4) as f64 * 45.0;
            let y = 160.0 + (i / 4) as f64 * 45.0;
            changes.push(Change::AddInstance {
                file: format!("sib{i}.cad.splash"),
                source: Some(format!(
                    "{header}let s = m.brep.fillet(m.brep.box({{size: [18mm 14mm 18mm] at: [0mm 7mm 0mm]}}), 1.5mm)\nobject(s)\n"
                )),
                name: Some(format!("sib{i}")),
                at: Some([x, y]),
            });
        }
        let r = session.commit("add parts", changes);
        assert!(r.ok, "initial commit failed: {}", r.text);

        // Merge `a` and `b` and apply a 1.5 mm intersection seam fillet.
        let plan = {
            let c = session.compiled.as_ref().unwrap();
            let ev = session.last.as_ref().unwrap();
            crate::merge::merge_plan(c, ev, &["a/a".to_string(), "b/b".to_string()]).expect("merge plan")
        };
        let r = session.commit(&plan.summary, plan.changes);
        assert!(r.ok, "merge failed: {}", r.text);
        let bevel_edits = {
            let c = session.compiled.as_ref().unwrap();
            crate::merge::seam_bevel_edits(c, &plan.instance, 1.5, false).expect("seam bevel edits")
        };
        let r = session.commit("seam fillet 1.5mm", bevel_edits);
        assert!(r.ok, "seam fillet failed: {}", r.text);

        let c = session.compiled.as_ref().unwrap().clone();
        let ev = session.last.as_ref().unwrap().clone();
        let merged_obj = ev
            .plate
            .placed_parts()
            .find(|p| p.object.starts_with(&format!("{}/", plan.instance)))
            .expect("merged part on plate")
            .object
            .clone();
        let op1_feat = format!("{}/op1", plan.instance);
        assert!(can_union_split(&c, &ev, &merged_obj, &op1_feat));

        // 1. Measure one-time split + transient scene preparation.
        let t_prep = Instant::now();
        let split = session.subobject_split(&merged_obj, &op1_feat, None).expect("subobject_split");
        let sub_name = format!("{merged_obj}~sub");
        let split_scene = crate::plate_scene::build_subobject_preview(
            &ev,
            &session.model.name,
            split.part,
            &split.static_mesh,
            &sub_name,
            &split.moving_mesh,
            None,
            None,
        );
        let prep_ms = t_prep.elapsed().as_secs_f64() * 1000.0;
        assert!(split_scene.elements.iter().any(|e| e.name == merged_obj));
        assert!(split_scene.elements.iter().any(|e| e.name == sub_name));

        // 2. Measure 60 frames of live GPU nudge matrix updates.
        let t_nudge = Instant::now();
        let mut last_pose = None;
        for step in 1..=60 {
            let at = [split.own_place.0[0] + step as f64 * 0.25, split.own_place.0[1], split.own_place.0[2]];
            last_pose = split.delta_pose_m(at, split.own_place.1, split.own_place.2);
        }
        let nudge_60_ms = t_nudge.elapsed().as_secs_f64() * 1000.0;
        let pose = last_pose.expect("delta_pose_m");
        assert!((pose[0][3] - 0.015).abs() < 1e-4, "expected +15mm (+0.015m) X nudge, got {:?}", pose);

        // 3. Measure accelerated fallback preview_param + build_preview_on on the same 9-part plate.
        let key = format!("{op1_feat}.at");
        let val = fab_model::params::PValue::Point(vec![
            split.own_place.0[0] + 6.0,
            split.own_place.0[1],
            split.own_place.0[2],
        ]);
        let t_prev = Instant::now();
        let (_, ev_prev, _) = session.preview_param(&key, &val, None).expect("preview_param");
        let _prev_scene = crate::plate_scene::build_preview_on(&ev_prev, &session.model.name, fab_printability::SurfaceOverlay::None, None, None);
        let prev_ms = t_prev.elapsed().as_secs_f64() * 1000.0;

        println!(
            "subobject drag perf (9-part plate w/ beveled merge): prep={prep_ms:.1} ms, 60x GPU nudge={nudge_60_ms:.3} ms ({:.2} us/frame), fallback preview_param+scene={prev_ms:.1} ms",
            nudge_60_ms * 1000.0 / 60.0
        );
    }
}
