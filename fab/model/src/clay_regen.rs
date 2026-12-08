//! A B-rep part's clay across edits of the part: the bridge between an exact body's durable
//! faces ([`EvaluatedBody`]) and the clay island's plain anchor data, and the cache that moves
//! an island along with its face instead of baking it anew ([`evaluate_brep_clay`]).

use makepad_csg_brep_model::engine::EvaluatedBody;
use makepad_csg_graph::{SdfNode, SdfShape};
use makepad_csg_graph::edges::{DurableFaceRef, Face, FaceName, FaceResolve, FeatureRef, RigidFaceFrame, Role};
use makepad_csg_mesh::mesh::TriMesh;
use makepad_csg_sdf::clay::{AnchorFace, AnchorFeature, AnchorRole, AnchorStatus, ClayAnchor, ClayIsland, ReanchorReason, RigidPose, BAND_HALF_CELLS};
use makepad_csg_sdf::clay_regen::{bake_island, closest_point_on_triangle, regen_bounds, regenerate_tiers_1_2, CellTriHash, RegenTier, Tier3ReplayPlan};
use makepad_csg_sdf::mesh_field::MeshField;
use makepad_csg_sdf::strokes::{StrokeAnchorRecord, Strokes};
use std::collections::HashMap;
use std::sync::Arc;

type P3 = [f64; 3];

pub fn pose_from_frame(f: RigidFaceFrame) -> RigidPose {
    RigidPose { origin: f.origin, u: f.u, v: f.v, normal: f.normal }
}

pub fn frame_from_pose(p: RigidPose) -> RigidFaceFrame {
    RigidFaceFrame { origin: p.origin, u: p.u, v: p.v, normal: p.normal }
}

const FACES: [(Face, AnchorFace); 11] = [
    (Face::Top, AnchorFace::Top),
    (Face::Bottom, AnchorFace::Bottom),
    (Face::Left, AnchorFace::Left),
    (Face::Right, AnchorFace::Right),
    (Face::Front, AnchorFace::Front),
    (Face::Back, AnchorFace::Back),
    (Face::Wall, AnchorFace::Wall),
    (Face::Start, AnchorFace::Start),
    (Face::End, AnchorFace::End),
    (Face::Cut, AnchorFace::Cut),
    (Face::Floor, AnchorFace::Floor),
];

/// A role without the step keys inside it: what [`Role::matches_durable`] compares.
/// Returns `None` for internal boolean provenance tags (`Role::Operand`), which are not durable.
pub fn anchor_role_from_graph(r: &Role) -> Option<AnchorRole> {
    Some(match r {
        Role::Named(face) => AnchorRole::Named(FACES.iter().find(|(f, _)| f == face).unwrap().1),
        Role::Side(i) => AnchorRole::Side(*i),
        Role::Inner(of) => AnchorRole::Inner(match of {
            Some(n) => Some(Box::new(anchor_role_from_graph(&n.role)?)),
            None => None,
        }),
        Role::Blend(a, b) => AnchorRole::Blend(Box::new(anchor_role_from_graph(&a.role)?), Box::new(anchor_role_from_graph(&b.role)?)),
        Role::Corner(round) => AnchorRole::Corner(round.iter().map(|n| anchor_role_from_graph(&n.role)).collect::<Option<Vec<_>>>()?),
        Role::Operand(_) => return None,
    })
}

/// The role back, its inner names under a zero key: [`Role::matches_durable`] never reads one.
pub fn graph_role_from_anchor(r: &AnchorRole) -> Role {
    let name = |r: &AnchorRole| FaceName { origin: [0; 32], role: graph_role_from_anchor(r) };
    match r {
        AnchorRole::Named(face) => Role::Named(FACES.iter().find(|(_, f)| f == face).unwrap().0),
        AnchorRole::Side(i) => Role::Side(*i),
        AnchorRole::Inner(of) => Role::Inner(of.as_ref().map(|r| Box::new(name(r)))),
        AnchorRole::Blend(a, b) => Role::Blend(Box::new(name(a)), Box::new(name(b))),
        AnchorRole::Corner(round) => Role::Corner(round.iter().map(name).collect()),
    }
}

pub fn durable_from_anchor(feature: &AnchorFeature, role: &AnchorRole) -> DurableFaceRef {
    DurableFaceRef { feature: FeatureRef { id: feature.id.clone(), instance: feature.instance }, role: graph_role_from_anchor(role) }
}

fn triangle(mesh: &TriMesh, t: &[u32; 3]) -> Option<[P3; 3]> {
    let p = |i: u32| mesh.vertices.get(i as usize).map(|v| [v.x, v.y, v.z]);
    Some([p(t[0])?, p(t[1])?, p(t[2])?])
}

fn distance_to(p: P3, tri: [P3; 3]) -> f64 {
    let q = closest_point_on_triangle(p, tri);
    (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f64>().sqrt()
}

/// The triangle of `body` nearest `p0` and its distance: of those that face `normal_hint`
/// (their normal within about 75 degrees of it) when one is within `max_dist_mm`, else of all.
/// O(triangles).
fn nearest_triangle(body: &EvaluatedBody, p0: P3, normal_hint: Option<[f32; 3]>, max_dist_mm: f64) -> Option<(f64, usize)> {
    let hint = normal_hint.map(|n| n.map(f64::from));
    let (mut facing, mut any): (Option<(f64, usize)>, Option<(f64, usize)>) = (None, None);
    for (i, t) in body.mesh.triangles.iter().enumerate() {
        let Some(tri) = triangle(&body.mesh, t) else { continue };
        let d = distance_to(p0, tri);
        if d > max_dist_mm {
            continue;
        }
        if any.is_none_or(|(best, _)| d < best) {
            any = Some((d, i));
        }
        if let Some(h) = hint.filter(|_| facing.is_none_or(|(best, _)| d < best)) {
            let (e0, e1): (P3, P3) = (std::array::from_fn(|k| tri[1][k] - tri[0][k]), std::array::from_fn(|k| tri[2][k] - tri[0][k]));
            let n = [e0[1] * e1[2] - e0[2] * e1[1], e0[2] * e1[0] - e0[0] * e1[2], e0[0] * e1[1] - e0[1] * e1[0]];
            let (ln, lh) = ((0..3).map(|k| n[k] * n[k]).sum::<f64>().sqrt(), (0..3).map(|k| h[k] * h[k]).sum::<f64>().sqrt());
            if ln > 0.0 && lh > 0.0 && (0..3).map(|k| n[k] * h[k]).sum::<f64>() >= 0.25 * ln * lh {
                facing = Some((d, i));
            }
        }
    }
    facing.or(any)
}

/// [`capture_anchor_for_stroke`] with how far the stroke's first point is from the face.
pub fn capture_anchor_near(body: &EvaluatedBody, p0: P3, normal_hint: Option<[f32; 3]>, max_dist_mm: f64) -> Option<(f64, StrokeAnchorRecord)> {
    let (d, tri) = nearest_triangle(body, p0, normal_hint, max_dist_mm)?;
    let (face, frame) = body.durable_face_for_triangle(tri)?;
    let feature = AnchorFeature { id: face.feature.id, instance: face.feature.instance };
    Some((d, StrokeAnchorRecord { feature, role: anchor_role_from_graph(&face.role)?, bake_pose: pose_from_frame(frame) }))
}

/// The face of `body` a sculpt stroke lands on: the one under the triangle nearest the
/// stroke's first model-frame point `p0`, among those facing `normal_hint` (the brush's
/// contact normal) when it has one, as a record a strokes file keeps: the face's durable name
/// and its frame now. `None` with no triangle within `max_dist_mm`, or on a face without a name.
pub fn capture_anchor_for_stroke(body: &EvaluatedBody, p0: [f64; 3], normal_hint: Option<[f32; 3]>, max_dist_mm: f64) -> Option<StrokeAnchorRecord> {
    capture_anchor_near(body, p0, normal_hint, max_dist_mm).map(|(_, record)| record)
}

/// `primary`'s face on `body` as it stands now, when a stroke starting at `p0` is within
/// `reach_mm` of it (on it, or on clay raised from it): the anchor the stroke keeps instead
/// of taking the nearest face's. `None` when the face is split, gone or too far.
pub fn reuse_anchor(body: &EvaluatedBody, primary: &StrokeAnchorRecord, p0: [f64; 3], reach_mm: f64) -> Option<StrokeAnchorRecord> {
    let target = durable_from_anchor(&primary.feature, &primary.role);
    let FaceResolve::Resolved { face_index, frame } = body.resolve_durable_face(&target, Some(frame_from_pose(primary.bake_pose))) else { return None };
    let near = body.mesh.triangles.iter().zip(body.tri_face.iter()).any(|(t, f)| *f == face_index && triangle(&body.mesh, t).is_some_and(|tri| distance_to(p0, tri) <= reach_mm));
    near.then(|| StrokeAnchorRecord { feature: primary.feature.clone(), role: primary.role.clone(), bake_pose: pose_from_frame(frame) })
}

/// Where an anchor's face is on `body`: its frame when it is one face, else why the island
/// must hold its last pose. It never settles for a nearby or an opposite face.
fn resolve(body: &EvaluatedBody, feature: &AnchorFeature, role: &AnchorRole, last: RigidPose) -> (Option<RigidPose>, AnchorStatus) {
    match body.resolve_durable_face(&durable_from_anchor(feature, role), Some(frame_from_pose(last))) {
        FaceResolve::Resolved { frame, .. } => (Some(pose_from_frame(frame)), AnchorStatus::Bound),
        FaceResolve::Ambiguous { candidates } => {
            let candidates = candidates.into_iter().map(|(face, frame)| (face, pose_from_frame(frame))).collect();
            (None, AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceSplit, candidates })
        }
        FaceResolve::Missing => (None, AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceDeleted, candidates: Vec::new() }),
    }
}

/// One part's clay as last built.
#[derive(Clone)]
pub struct PartClayCache {
    /// What the strokes file held ([`log_key`]).
    pub strokes_key: u64,
    /// The body's mesh, by its allocation: the same one is the same body.
    pub body_mesh_ptr: usize,
    /// That mesh, kept so its address names no other.
    pub body_mesh: Arc<TriMesh>,
    pub island: Arc<ClayIsland>,
    pub cell_hashes: CellTriHash,
    pub pending_tier3: Option<PendingTier3>,
}

/// A partial replay a part's clay still wants after a transfer
/// ([`makepad_csg_sdf::clay_regen::execute_tier3_partial_replay`]): run in the background, its
/// island then taken by [`ClayRegenCache::install_tier3`].
#[derive(Clone, Debug)]
pub struct PendingTier3 {
    pub part_object: String,
    /// The key of the part's field holding the transferred island (set by the evaluator).
    pub tier2_shape_key: [u8; 32],
    pub mesh: Arc<TriMesh>,
    pub strokes: Arc<Strokes>,
    pub plan: Tier3ReplayPlan,
}

/// The evaluator's clay and its mesh distance fields, by part.
#[derive(Default)]
pub struct ClayRegenCache {
    pub parts: HashMap<String, PartClayCache>,
    /// One part-local island per non-B-rep part, keyed by its unsculpted base and stroke log.
    local_islands: HashMap<String, ([u8; 32], u64, Arc<ClayIsland>)>,
    /// Each part's body as a distance field, by the mesh it was made from.
    fields: HashMap<String, (Arc<TriMesh>, Arc<MeshField>)>,
    /// Clay baked elsewhere at the pitch the next build switches its log to
    /// ([`Self::seed_pitch`]), by part: the log it is of ([`pitch_log_key`]) and its island.
    pitch_seeds: HashMap<String, (u64, Arc<ClayIsland>)>,
}

impl ClayRegenCache {
    /// `mesh` as the distance field the part's clay lies over: made once for each mesh.
    pub fn base_field(&mut self, part_object: &str, mesh: &Arc<TriMesh>) -> Arc<MeshField> {
        if let Some((_, field)) = self.fields.get(part_object).filter(|(of, _)| Arc::ptr_eq(of, mesh)) {
            return field.clone();
        }
        let field = Arc::new(crate::mech::mesh_field(mesh));
        self.fields.insert(part_object.to_string(), (mesh.clone(), field.clone()));
        field
    }

    /// Apply a non-B-rep part's clay in its model frame. Keep the last baked or GPU-seeded
    /// island across placement and print edits. Analytic bases keep their legacy stroke tubes.
    pub(super) fn local_clay(&mut self, part: &str, base: SdfShape, strokes: &Arc<Strokes>, analytic: bool) -> SdfShape {
        let base_key = base.key();
        let strokes_key = log_key(strokes);
        if let Some((_, _, island)) = self.local_islands.get(part).filter(|(b, s, _)| *b == base_key && *s == strokes_key) {
            return base.with_clay(island.clone());
        }
        self.local_islands.remove(part);
        let shape = if let Some(island) = self.take_pitch_seed(part, strokes).filter(|island| island.anchor == ClayAnchor::PartLocal) {
            base.with_clay(island)
        } else if !strokes.has_shape() {
            spray_field(base, strokes, strokes.clay_pitch())
        } else if analytic {
            base.sculpted(strokes.clone())
        } else {
            base.clay_sculpted(strokes.clone(), strokes.clay_pitch())
        };
        if let SdfNode::Clay { island, .. } = shape.sculpt_root() {
            self.local_islands.insert(part.to_string(), (base_key, strokes_key, island.clone()));
        }
        shape
    }

    /// The key of the field that holds `part_object`'s transferred island, on the replay it
    /// still wants: what [`Self::install_tier3`] is asked by.
    pub fn set_tier3_key(&mut self, part_object: &str, tier2_shape_key: [u8; 32]) {
        if let Some(pending) = self.parts.get_mut(part_object).and_then(|c| c.pending_tier3.as_mut()) {
            pending.tier2_shape_key = tier2_shape_key;
        }
    }

    /// Take `refined`, the partial replay of `part_object`'s transferred island, as the part's
    /// clay: the next build starts from it and asks for no replay. Refused (false, nothing
    /// changed) unless the part still waits for the replay of the field keyed
    /// `tier2_shape_key`: its body or its log moved on, or the replay was taken already.
    /// O(1), and O(triangles) hashes again when the replay moved the island's box.
    pub fn install_tier3(&mut self, part_object: &str, tier2_shape_key: [u8; 32], refined: Arc<ClayIsland>) -> bool {
        let Some(entry) = self.parts.get_mut(part_object).filter(|c| c.pending_tier3.as_ref().is_some_and(|p| p.tier2_shape_key == tier2_shape_key)) else { return false };
        if regen_bounds(&refined) != regen_bounds(&entry.island) {
            entry.cell_hashes = cell_hashes(&entry.body_mesh, &refined);
        }
        entry.island = refined;
        entry.pending_tier3 = None;
        true
    }

    /// `island` is `part_object`'s log baked at another pitch (`strokes_key`: that log at that
    /// pitch, [`pitch_log_key`]) over the part's body as it is, off this evaluator (the GPU's
    /// bulk replay): the next build that bakes the part cold for that very log takes it in
    /// place of the bake ([`Self::take_pitch_seed`]). O(1).
    pub fn seed_pitch(&mut self, part_object: &str, strokes_key: u64, island: Arc<ClayIsland>) {
        self.pitch_seeds.insert(part_object.to_string(), (strokes_key, island));
    }

    /// Drop the seeds no build took (the build they were for did not reach their part).
    pub fn clear_pitch_seeds(&mut self) {
        self.pitch_seeds.clear();
    }

    /// The island seeded for `part_object`, when it is of `strokes` at its pitch; a seed of
    /// another log is dropped. One map lookup when nothing is seeded (every build's case but
    /// a pitch switch's).
    pub fn take_pitch_seed(&mut self, part_object: &str, strokes: &Strokes) -> Option<Arc<ClayIsland>> {
        let (key, island) = self.pitch_seeds.remove(part_object)?;
        (island.pitch == strokes.clay_pitch() && key == log_key(strokes)).then_some(island)
    }

    /// Drop the parts `keep` does not name (parts no longer on the plate).
    pub fn retain(&mut self, keep: &dyn Fn(&str) -> bool) {
        self.parts.retain(|part, _| keep(part));
        self.local_islands.retain(|part, _| keep(part));
        self.fields.retain(|part, _| keep(part));
    }
}

/// [`log_key`] of `strokes` once its clay pitch is set to `pitch_mm` (what
/// [`ClayRegenCache::seed_pitch`] names a log by). A copy of the log: O(its strokes).
pub fn pitch_log_key(strokes: &Strokes, pitch_mm: f32) -> u64 {
    let mut after = strokes.clone();
    after.set_clay_pitch(pitch_mm);
    log_key(&after)
}

/// What a log's clay is made of: its applied strokes, its palette's colours and its anchors.
fn log_key(strokes: &Strokes) -> u64 {
    let mut h = strokes.key();
    let mut mix = |v: u64| h = (h ^ v).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    for s in &strokes.palette {
        s.rgb.iter().for_each(|c| mix(u64::from(c.to_bits())));
    }
    for a in strokes.anchors() {
        mix(a.bake_pose.hash_u64());
    }
    h
}

/// `mesh`'s triangles by cell round `island`, as a regeneration compares them: over the box of
/// its bricks and its colour, grown by the band.
fn cell_hashes(mesh: &TriMesh, island: &ClayIsland) -> CellTriHash {
    let band = f64::from(BAND_HALF_CELLS * island.pitch);
    match regen_bounds(island) {
        Some((lo, hi)) => CellTriHash::build(mesh, &island.to_canonical, Some((lo.map(|c| c - band), hi.map(|c| c + band)))),
        None => CellTriHash::default(),
    }
}

fn reanchor_notice(part_object: &str, status: &AnchorStatus) -> Option<String> {
    match status {
        AnchorStatus::Bound => None,
        AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceSplit, candidates } => Some(format!(
            "'{part_object}': the face its sculpted clay is on was split into {}; the clay stays where it was until it is re-anchored",
            candidates.len()
        )),
        AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceDeleted, .. } => {
            Some(format!("'{part_object}': the face its sculpted clay is on is gone; the clay stays where it was until it is re-anchored"))
        }
    }
}

/// The box of an island's coloured bricks in the part's frame (a cell past them: what
/// [`ClayIsland::sample_color`] reaches).
pub fn color_bounds(island: &ClayIsland) -> Option<(P3, P3)> {
    let h = f64::from(island.pitch);
    let mut canonical: Option<(P3, P3)> = None;
    for (b, _) in island.colors.iter() {
        let (lo, hi): (P3, P3) = (b.map(|c| f64::from(8 * c - 1) * h), b.map(|c| f64::from(8 * c + 8) * h));
        canonical = Some(match canonical {
            None => (lo, hi),
            Some((a, z)) => (std::array::from_fn(|k| a[k].min(lo[k])), std::array::from_fn(|k| z[k].max(hi[k]))),
        });
    }
    if island.is_identity_transport { canonical } else { makepad_csg_sdf::clay::transform_aabb(canonical, &island.from_canonical) }
}

/// A field with a log that only sprays: the clay colour laid over the field as it is (an
/// island of colour and no brick). Under a placement's stretch, like every sculpt.
pub fn spray_field(shape: makepad_csg_graph::SdfShape, strokes: &Strokes, pitch: f32) -> makepad_csg_graph::SdfShape {
    use makepad_csg_graph::SdfNode;
    use makepad_csg_sdf::SdfDeform;
    let makepad_csg_graph::SdfShape { root, min, max, materials } = shape;
    let (stretch, root) = match root {
        SdfNode::Deform { deform: SdfDeform::Stretch { scale }, lipschitz, of } => (Some((scale, lipschitz)), *of),
        root => (None, root),
    };
    let of = match root {
        SdfNode::Sculpt { of, .. } | SdfNode::Clay { of, .. } => of,
        root => Box::new(root),
    };
    let island = ClayIsland::from_strokes(pitch, strokes, &|p| makepad_csg_sdf::distance(&of, makepad_csg_math::Vec3d::new(p[0], p[1], p[2])));
    let root = if island.colors.is_empty() && island.bricks.is_empty() { *of } else { SdfNode::Clay { island: Arc::new(island), of } };
    let root = match stretch {
        Some((scale, lipschitz)) => SdfNode::Deform { deform: SdfDeform::Stretch { scale }, lipschitz, of: Box::new(root) },
        None => root,
    };
    makepad_csg_graph::SdfShape { root, min, max, materials }
}

/// A B-rep part's clay over `new_body`: the cached island when neither the body nor the log
/// changed (O(1)); the cached island moved with its face, and transferred where the body
/// changed under it, when only the body did ([`regenerate_tiers_1_2`]); else a cold bake of
/// the log, anchored to the face its first clay stroke names ([`Strokes::primary_anchor`]),
/// or the island seeded for that bake ([`ClayRegenCache::seed_pitch`]).
/// Returns the island, the partial replay it still wants, and a notice when its face was
/// split or is gone (the island then holds its last pose; nothing waits on it).
pub fn evaluate_brep_clay(
    cache: &mut ClayRegenCache,
    part_object: &str,
    new_body: &EvaluatedBody,
    strokes: &Arc<Strokes>,
    pitch: f32,
) -> (Arc<ClayIsland>, Option<PendingTier3>, Option<String>) {
    let key = log_key(strokes);
    let mesh_ptr = Arc::as_ptr(&new_body.mesh) as usize;
    let cached = cache.parts.get(part_object).filter(|c| c.island.pitch == pitch);
    if let Some(c) = cached.filter(|c| c.strokes_key == key) {
        if c.body_mesh_ptr == mesh_ptr {
            return (c.island.clone(), c.pending_tier3.clone(), reanchor_notice(part_object, &c.island.anchor_status));
        }
        let (pose, status) = match &c.island.anchor {
            ClayAnchor::RigidFaceFrame { feature, role, current_pose, .. } => resolve(new_body, feature, role, *current_pose),
            ClayAnchor::PartLocal => (None, AnchorStatus::Bound),
        };
        let out = regenerate_tiers_1_2(&c.island, Some(&c.cell_hashes), &new_body.mesh, pose, status, strokes);
        let pending = |plan: Tier3ReplayPlan| PendingTier3 { part_object: part_object.to_string(), tier2_shape_key: [0; 32], mesh: new_body.mesh.clone(), strokes: strokes.clone(), plan };
        let pending_tier3 = match out.tier {
            RegenTier::Tier2Transfer => out.tier3_plan.map(pending),
            // The replay a transfer before this move still wants, on the body as it is now.
            RegenTier::Tier1Rigid => c.pending_tier3.as_ref().map(|p| pending(p.plan.clone())),
            RegenTier::HeldNeedsReanchor => None,
        };
        let island = Arc::new(out.island);
        let notice = reanchor_notice(part_object, &island.anchor_status);
        let entry = PartClayCache { strokes_key: key, body_mesh_ptr: mesh_ptr, body_mesh: new_body.mesh.clone(), island: island.clone(), cell_hashes: out.cell_hashes, pending_tier3: pending_tier3.clone() };
        cache.parts.insert(part_object.to_string(), entry);
        return (island, pending_tier3, notice);
    }
    // A cold bake. An island whose face cannot be found holds the pose it last had (the
    // cache's, for the same anchor), else the one it was drawn at.
    let anchor = strokes.primary_anchor().map(|(_, record)| record.clone()).map(|record| {
        let last = cached
            .and_then(|c| match &c.island.anchor {
                ClayAnchor::RigidFaceFrame { feature, role, bake_pose, current_pose } if *feature == record.feature && *role == record.role && bake_pose.approx_eq(&record.bake_pose, 1e-9) => Some(*current_pose),
                _ => None,
            })
            .unwrap_or(record.bake_pose);
        let (pose, status) = resolve(new_body, &record.feature, &record.role, last);
        (record, pose.unwrap_or(last), status)
    });
    // This log baked at this pitch elsewhere (a pitch switch replayed in bulk), for the anchor
    // and pose this bake resolves: taken as it is. Else baked here.
    let seeded = cache.take_pitch_seed(part_object, strokes).filter(|island| match &anchor {
        Some((record, pose, status)) => {
            island.anchor == ClayAnchor::RigidFaceFrame { feature: record.feature.clone(), role: record.role.clone(), bake_pose: record.bake_pose, current_pose: *pose } && island.anchor_status == *status
        }
        None => island.anchor == ClayAnchor::PartLocal,
    });
    let island = match seeded {
        Some(island) => island,
        None => {
            let field = cache.base_field(part_object, &new_body.mesh);
            let base = |p: P3| field.signed64(makepad_csg_math::Vec3d::new(p[0], p[1], p[2]));
            Arc::new(bake_island(pitch, strokes, anchor.as_ref().map(|(record, pose, status)| (record, *pose, status.clone())), &base))
        }
    };
    let cell_hashes = cell_hashes(&new_body.mesh, &island);
    let notice = reanchor_notice(part_object, &island.anchor_status);
    cache.parts.insert(part_object.to_string(), PartClayCache { strokes_key: key, body_mesh_ptr: mesh_ptr, body_mesh: new_body.mesh.clone(), island: island.clone(), cell_hashes, pending_tier3: None });
    (island, None, notice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{Evaluated, Evaluator};
    use crate::{Change, Edit, FabModel, Modelling};
    use fab_paint_field::StrokeOp;
    use fab_plate::machine::Machine;
    use makepad_csg_graph::SdfNode;
    use makepad_csg_sdf::clay::ClayBrickEntry;
    use std::collections::BTreeMap;

    const F: &str = "t.cad.splash";
    const STROKES: &str = "t.strokes";

    fn setup(body: &str) -> (FabModel, Evaluator, Evaluated) {
        let source = format!("use mod.model.*\nuse mod.fab.*\nlet m = mod.model\n\n{body}\nm.strokes(\"{STROKES}\")");
        let model = FabModel::with_script_files("test", F, &source, BTreeMap::new(), BTreeMap::from([(STROKES.into(), Arc::new(Strokes::new()))]));
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), Modelling::Exact);
        let (_, before) = model.evaluate(&mut eval, None).unwrap();
        (model, eval, before)
    }

    fn apply(model: &mut FabModel, eval: &mut Evaluator, changes: &[Change]) -> Evaluated {
        // Each request has its own id: the head it starts from.
        let request = format!("edit {:?}", model.head());
        model.apply(eval, &request, model.head(), changes, None).expect("the edit applies").1.expect("the edit builds").1
    }

    fn set(site: &str, value: &str) -> Change {
        Change::Script { file: F.into(), edit: Edit::Set { site: site.into(), value: value.into() } }
    }

    fn stroke(op: StrokeOp, rgb: Option<[f32; 3]>, radius: f64, at: P3, plane: Option<([f32; 3], [f32; 3])>) -> Change {
        Change::Stroke { file: STROKES.into(), op, rgb, radius, strength: 1.0, points: vec![at], plane, finish: None }
    }

    fn island(ev: &Evaluated) -> &Arc<ClayIsland> {
        match ev.fields[0].as_ref().expect("the part has a field").shape.sculpt_root() {
            SdfNode::Clay { island, .. } => island,
            _ => panic!("the part's field holds no clay"),
        }
    }

    fn field_at(ev: &Evaluated, p: P3) -> f64 {
        makepad_csg_sdf::distance(&ev.fields[0].as_ref().unwrap().shape.root, makepad_csg_math::Vec3d::new(p[0], p[1], p[2]))
    }

    fn slot_at(ev: &Evaluated, model_point: P3) -> u8 {
        let paint = ev.paint[0].as_ref().expect("the part has paint");
        let m = &paint.to_printer;
        paint.slot_at(std::array::from_fn(|r| m[r][0] * model_point[0] + m[r][1] * model_point[1] + m[r][2] * model_point[2] + m[r][3]))
    }

    /// The model box of the one object, and the middle of its +x face.
    fn right_face(ev: &Evaluated) -> (P3, P3, P3) {
        let (lo, hi) = ev.objects.iter().find_map(|o| o.bounds).unwrap();
        (lo, hi, [hi[0], (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5])
    }

    /// A pitch switch whose log was replayed in bulk off the evaluator (the GPU's replay; here
    /// its CPU twin, which the kernels match bit for bit): the build takes the seeded island
    /// with its anchor and pose in place of a cold bake, and bakes as ever when the seed is
    /// of another log.
    #[test]
    fn pitch_switch_takes_the_seeded_gpu_replay_with_its_anchor_and_pose_else_bakes() {
        use fab_sdf_engine::clay_gpu::{materialize_raw_twin, replay_twin, ClayPreparedBase, ClayReplayPlan, GPU_MATERIALIZE_THRESHOLD, GPU_REPLAY_DAB_THRESHOLD};
        // `log` replayed at `pitch` over the clay base of `ev`'s part, in its island's frame.
        let replayed = |ev: &Evaluated, log: &Strokes, pitch: f32| -> Arc<ClayIsland> {
            let SdfNode::Clay { island, of } = ev.fields[0].as_ref().unwrap().shape.sculpt_root() else { panic!("the part's field holds no clay") };
            let (plan, from) = ClayReplayPlan::from_anchored(pitch, log, &island.anchor, &island.anchor_status, &|p| makepad_csg_sdf::distance(of, makepad_csg_math::Vec3d::new(p[0], p[1], p[2])));
            assert!(plan.dabs() >= GPU_REPLAY_DAB_THRESHOLD && plan.born_dab.iter().filter(|b| **b != u32::MAX).count() >= GPU_MATERIALIZE_THRESHOLD, "a log the pitch switch sends to the GPU");
            let prepared = ClayPreparedBase::compile(of).unwrap();
            let raw = materialize_raw_twin(&prepared.program, &prepared.slots, &plan.coords, pitch, from.map(|r| r.map(|v| v as f32)));
            Arc::new(replay_twin(&plan, &raw).into_island(pitch, island.anchor.clone(), island.anchor_status.clone()))
        };
        let pitch = |mm: f32| Change::ClayPitch { file: STROKES.into(), pitch_mm: mm };
        for (case, body, brep) in [
            ("an anchored island moved with its face", "let block = m.brep.box({size: [40mm 31mm 21mm]})\nobject(block)", true),
            ("a part-local island on a meshed solid", "let block = m.box({size: [41mm 31mm 21mm]})\nobject(block)", false),
        ] {
            // Three gestures of six dabs on the +x face, the first one red; then (the B-rep)
            // the box widens, so its island stands 5 mm from where it was baked.
            let build = || {
                let (mut model, mut eval, before) = setup(body);
                let (_, _, on_face) = right_face(&before);
                let gesture = |op, rgb, row: f64| Change::Stroke {
                    file: STROKES.into(), op, rgb, radius: 1.0, strength: 0.8, plane: None, finish: None,
                    points: (0..7).map(|i| [on_face[0], on_face[1] - 1.5 + 0.5 * f64::from(i), on_face[2] - 1.0 + row]).collect(),
                };
                let mut ev = apply(&mut model, &mut eval, &[gesture(StrokeOp::ClayAdd, Some([1.0, 0.0, 0.0]), 0.0), gesture(StrokeOp::Raise, None, 1.0), gesture(StrokeOp::ClayCarve, None, 2.0)]);
                if brep {
                    ev = apply(&mut model, &mut eval, &[set("block.size.0", "50mm")]);
                }
                (model, eval, ev, on_face)
            };
            // The model's own bake at 0.4 mm: what the replay must stand in for.
            let (mut model, mut eval, _, _) = build();
            let exact_ev = apply(&mut model, &mut eval, &[pitch(0.4)]);
            let exact = island(&exact_ev).clone();

            let (mut model, mut eval, ev, on_face) = build();
            let part = ev.plate.parts[0].object.clone();
            let log = model.state().strokes[STROKES].clone();
            assert_eq!((island(&ev).pitch, island(&ev).is_identity_transport), (0.2, !brep), "{case}");
            let seed = replayed(&ev, &log, 0.4);
            // A seed of another log is never taken: the build bakes, exactly as without one.
            eval.seed_clay_pitch(&part, pitch_log_key(&log, 0.4) ^ 1, seed.clone());
            let baked = apply(&mut model, &mut eval, &[pitch(0.4)]);
            assert!(!Arc::ptr_eq(island(&baked), &seed), "{case}: a seed of another log was taken");
            assert_eq!((island(&baked).bricks.signature(), island(&baked).colors.signature()), (exact.bricks.signature(), exact.colors.signature()), "{case}: the fallback is the model's own bake");
            // Back at 0.2 mm, the switch seeded with the replay of this very log takes it.
            let ev = apply(&mut model, &mut eval, &[pitch(0.2)]);
            let log = model.state().strokes[STROKES].clone();
            let seed = replayed(&ev, &log, 0.4);
            eval.seed_clay_pitch(&part, pitch_log_key(&log, 0.4), seed.clone());
            let switched = apply(&mut model, &mut eval, &[pitch(0.4)]);
            let got = island(&switched);
            assert!(Arc::ptr_eq(got, &seed), "{case}: the build baked the log instead of taking the replay");
            // Anchor and pose are the bake's own, and the field is within the GPU's f32 units.
            assert_eq!((&got.anchor, &got.anchor_status, got.from_canonical, got.is_identity_transport), (&exact.anchor, &exact.anchor_status, exact.from_canonical, !brep), "{case}");
            assert_eq!(switched.clay_anchors, exact_ev.clay_anchors, "{case}");
            assert_eq!((got.pitch, got.bricks.len(), got.base_at_bake.len(), got.local_bounds, got.bounds), (0.4, exact.bricks.len(), exact.base_at_bake.len(), exact.local_bounds, exact.bounds), "{case}: the bake's bricks");
            assert_eq!((got.colors.len(), got.finishes.len()), (exact.colors.len(), exact.finishes.len()), "{case}: and its painted bricks");
            let mut worst = 0;
            for (b, want) in exact.bricks.iter() {
                let have = got.bricks.get(b).unwrap_or_else(|| panic!("{case}: brick {b:?} is missing"));
                for i in 0..512 {
                    worst = worst.max((i32::from(have.voxel(i).unwrap()) - i32::from(want.voxel(i).unwrap())).abs());
                }
            }
            assert!(worst <= 2, "{case}: the field is {worst} units from the model's bake");
            // What reads the plate reads the replay: the field, its box and the red clay's paint.
            let moved = [on_face[0] + if brep { 5.0 } else { 0.0 }, on_face[1], on_face[2] - 1.0];
            assert!(field_at(&switched, [moved[0] + 0.5, moved[1], moved[2]]) < 0.0, "{case}: the clay stands on the face");
            assert_eq!(slot_at(&switched, moved), slot_at(&exact_ev, moved), "{case}: the clay's colour");
            assert_ne!(slot_at(&switched, moved), 0, "{case}");
            assert_eq!((switched.fields[0].as_ref().unwrap().shape.min, switched.fields[0].as_ref().unwrap().shape.max), (exact_ev.fields[0].as_ref().unwrap().shape.min, exact_ev.fields[0].as_ref().unwrap().shape.max), "{case}: the field's box");
            let again = apply(&mut model, &mut eval, &[Change::ArrangeGap(Some(3.0))]);
            assert!(Arc::ptr_eq(island(&again), &seed), "{case}: changing the plate gap rebaked the log");
            if !brep {
                let finer = apply(&mut model, &mut eval, &[pitch(0.2)]);
                assert_eq!(island(&finer).pitch, 0.2);
                assert!(!Arc::ptr_eq(island(&finer), &seed), "a pitch edit kept the old island");
                let edited = apply(&mut model, &mut eval, &[stroke(StrokeOp::ClayAdd, None, 0.75, on_face, None)]);
                assert_ne!(island(&edited).bricks.signature(), island(&finer).bricks.signature(), "a stroke edit kept the old clay");
                assert!(!Arc::ptr_eq(island(&edited), island(&finer)));
            }
        }
    }

    #[test]
    fn brep_edit_widen_plus_10mm_transports_clay_and_invalidates_part_paint_key() {
        let (mut model, mut eval, before) = setup("let block = m.brep.box({size: [40mm 30mm 20mm]})\nobject(block)");
        let (_, _, on_face) = right_face(&before);
        // A red bump on the +x face: the commit anchors it to that face by name.
        let sculpted = apply(&mut model, &mut eval, &[stroke(StrokeOp::ClayAdd, Some([1.0, 0.0, 0.0]), 1.5, on_face, None)]);
        let log = model.state().strokes[STROKES].clone();
        let (id, record) = log.primary_anchor().expect("the stroke is anchored");
        assert_eq!((id, log.stroke(0).anchor_id, log.anchors().len()), (1, 1, 1));
        assert_eq!((&record.role, record.feature.id.as_str(), record.feature.instance), (&AnchorRole::Named(AnchorFace::Right), "box", 0));
        assert!(record.bake_pose.normal[0] > 0.999 && (record.bake_pose.origin[0] - on_face[0]).abs() < 1e-9, "the face's frame: {:?}", record.bake_pose);
        let reloaded = Strokes::from_bytes(&log.to_bytes()).unwrap();
        assert_eq!((reloaded.anchors(), reloaded.stroke(0).anchor_id), (log.anchors(), 1), "the anchor is in the strokes file");
        let was = island(&sculpted).clone();
        assert!(was.is_identity_transport && matches!(was.anchor, ClayAnchor::RigidFaceFrame { .. }));
        assert_eq!(sculpted.clay_anchors, vec![Some(AnchorStatus::Bound)]);
        let bump = |x: f64| [x + 0.8, on_face[1], on_face[2]];
        assert!(field_at(&sculpted, bump(on_face[0])) < 0.0 && slot_at(&sculpted, on_face) != 0);
        // The same build again is the same island: nothing is baked twice.
        let (_, again) = model.evaluate(&mut eval, None).unwrap();
        assert!(Arc::ptr_eq(island(&again), &was));

        // The box widens by 10 mm: its +x face moves 5 mm out, and the clay with it.
        let widened = apply(&mut model, &mut eval, &[set("block.size.0", "50mm")]);
        assert_eq!(widened.clay_anchors, vec![Some(AnchorStatus::Bound)]);
        assert!(widened.pending_clay_tier3.is_empty() && widened.warnings.iter().all(|w| !w.contains("re-anchored")));
        let now = island(&widened);
        let m = now.from_canonical;
        assert!(!now.is_identity_transport && (m[0][3] - 5.0).abs() < 1e-9 && m[1][3].abs() < 1e-9 && m[2][3].abs() < 1e-9, "the island moved by {:?}", [m[0][3], m[1][3], m[2][3]]);
        // No brick was sampled anew: the widened part's bricks are the bake's own.
        assert_eq!((now.bricks.len(), now.bricks.signature(), now.colors.signature()), (was.bricks.len(), was.bricks.signature(), was.colors.signature()));
        let mut shared = 0;
        for (b, entry) in was.bricks.iter() {
            if let (ClayBrickEntry::Data(a), Some(ClayBrickEntry::Data(z))) = (entry, now.bricks.get(b)) {
                assert!(Arc::ptr_eq(a, z), "brick {b:?} was sampled anew");
                shared += 1;
            }
        }
        assert!(shared > 8);
        let moved = [on_face[0] + 5.0, on_face[1], on_face[2]];
        assert!(field_at(&widened, bump(moved[0])) < 0.0, "the bump stands on the moved face");
        assert!(field_at(&widened, bump(on_face[0])) < -0.5 && field_at(&widened, bump(moved[0] + 1.5)) > 0.0, "and nowhere else");
        assert!((field_at(&widened, bump(moved[0])) - field_at(&sculpted, bump(on_face[0]))).abs() < 1e-4, "the same clay, 5 mm on");
        // Its colour moved too, so the part's paint keys anew for the slicer and the views.
        let (old_paint, new_paint) = (sculpted.paint[0].as_ref().unwrap(), widened.paint[0].as_ref().unwrap());
        assert_ne!(new_paint.key(), old_paint.key());
        assert_ne!(new_paint.shown_key(), old_paint.shown_key());
        assert!(slot_at(&widened, moved) != 0 && slot_at(&widened, moved) == slot_at(&sculpted, on_face));
        assert_eq!(slot_at(&widened, [on_face[0] - 0.05, on_face[1], on_face[2]]), 0, "where the bump was is the part's own colour");
        // A second stroke on the moved face keeps the island and its anchor's feature.
        let second = apply(&mut model, &mut eval, &[stroke(StrokeOp::ClayAdd, None, 1.0, [moved[0], moved[1] + 6.0, moved[2]], None)]);
        let log = model.state().strokes[STROKES].clone();
        assert_eq!((log.anchors().len(), log.stroke(1).anchor_id), (2, 2), "the face at its new frame is a second record");
        assert_eq!((&log.anchors()[1].role, &log.anchors()[1].feature), (&log.anchors()[0].role, &log.anchors()[0].feature));
        assert!(field_at(&second, bump(moved[0])) < 0.0 && field_at(&second, [moved[0] + 0.5, moved[1] + 6.0, moved[2]]) < 0.0, "both bumps stand on the moved face");
        assert_eq!(second.clay_anchors, vec![Some(AnchorStatus::Bound)]);
    }

    #[test]
    fn brep_face_split_and_delete_emit_needs_reanchor_never_jump_thin_wall() {
        // A 4 mm wall with a window through it, and a groove on its +x face beside the window.
        let (mut model, mut eval, before) = setup(
            "let wall = m.brep.box({size: [4mm 30mm 20mm]})\nlet slot = m.brep.box({size: [10mm 4mm 12mm] at: [0mm 0mm 0mm]})\nlet part = m.brep.subtract(wall, slot)\nobject(part)",
        );
        let (lo, hi, mid) = right_face(&before);
        assert!((hi[0] - lo[0] - 4.0).abs() < 1e-6);
        let groove = [hi[0], mid[1] + 8.0, mid[2]];
        let sculpted = apply(&mut model, &mut eval, &[stroke(StrokeOp::ClayCarve, None, 0.8, groove, None)]);
        assert_eq!(sculpted.clay_anchors, vec![Some(AnchorStatus::Bound)]);
        let was = island(&sculpted).clone();
        let (in_groove, left_inside, left_outside) = ([groove[0] - 0.1, groove[1], groove[2]], [lo[0] + 0.1, groove[1], groove[2]], [lo[0] - 0.1, groove[1], groove[2]]);
        let held = |ev: &Evaluated, what: &str| {
            let now = island(ev);
            assert!(now.is_identity_transport && now.bricks.signature() == was.bricks.signature(), "{what}: the clay was moved or sampled anew");
            assert!(field_at(ev, in_groove) > 0.0, "{what}: the groove left the +x face");
            assert!(field_at(ev, left_inside) < 0.0 && field_at(ev, left_outside) > 0.0 && (field_at(ev, left_inside) + 0.1).abs() < 1e-3, "{what}: the -x wall changed");
            assert!(ev.warnings.iter().any(|w| w.contains("re-anchored")), "{what}: no notice in {:?}", ev.warnings);
        };
        assert!(field_at(&sculpted, in_groove) > 0.0 && field_at(&sculpted, left_inside) < 0.0);

        // The window grows into a slot through the whole height: the +x face is two faces.
        let split = apply(&mut model, &mut eval, &[set("slot.size.2", "40mm")]);
        match &split.clay_anchors[..] {
            [Some(AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceSplit, candidates })] => {
                assert_eq!(candidates.len(), 2, "{candidates:?}");
                assert!(candidates.iter().all(|(_, pose)| pose.normal[0] > 0.999), "both are halves of the +x face");
            }
            other => panic!("the split face reads {other:?}"),
        }
        held(&split, "split");
        assert!(split.pending_clay_tier3.is_empty() && !split.plate.parts.is_empty());

        // The cut takes the whole +x side: its face is gone, and the build still succeeds.
        let gone = apply(&mut model, &mut eval, &[set("slot.size.0", "4mm"), set("slot.size.1", "40mm"), set("slot.at.0", "3mm")]);
        assert_eq!(gone.clay_anchors, vec![Some(AnchorStatus::NeedsReanchor { reason: ReanchorReason::FaceDeleted, candidates: Vec::new() })]);
        held(&gone, "deleted");
        assert!(!gone.plate.parts.is_empty());
        // The face back as one, the clay is bound to it again.
        let back = apply(&mut model, &mut eval, &[set("slot.size.0", "10mm"), set("slot.size.1", "4mm"), set("slot.size.2", "12mm"), set("slot.at.0", "0mm")]);
        assert_eq!(back.clay_anchors, vec![Some(AnchorStatus::Bound)]);
        assert!(back.warnings.iter().all(|w| !w.contains("re-anchored")) && field_at(&back, in_groove) > 0.0);
    }

    #[test]
    fn spray_only_strokes_file_materializes_clay_paint_in_evaluator() {
        // An exact box and an analytic one, each with a log that only sprays.
        for body in ["let block = m.brep.box({size: [20mm 16mm 12mm]})\nobject(block)", "let block = m.box({size: [20mm 16mm 12mm]})\nobject(block)"] {
            let (mut model, mut eval, before) = setup(body);
            let (_, _, on_face) = right_face(&before);
            let plane = Some((on_face.map(|c| c as f32), [1.0, 0.0, 0.0]));
            let sprayed = apply(&mut model, &mut eval, &[stroke(StrokeOp::Spraypaint { slot: 0 }, Some([0.0, 1.0, 0.0]), 2.0, on_face, plane)]);
            let log = &model.state().strokes[STROKES];
            assert!(log.has_clay() && log.has_clay_color() && !log.has_shape(), "{body}");
            let clay = island(&sprayed);
            assert!(clay.bricks.is_empty() && !clay.colors.is_empty(), "{body}: {} bricks, {} colour bricks", clay.bricks.len(), clay.colors.len());
            assert!(sprayed.paint[0].as_ref().unwrap().clay.is_some(), "{body}");
            assert_ne!(slot_at(&sprayed, on_face), 0, "{body}: the sprayed face prints in the spray's colour");
            assert_eq!(slot_at(&sprayed, [on_face[0], on_face[1] + 6.0, on_face[2]]), 0, "{body}: past the brush it is the part's own");
            // The field is the body's own: a spray moves no surface.
            assert!(field_at(&sprayed, on_face).abs() < 1e-3 && field_at(&sprayed, [on_face[0] - 1.0, on_face[1], on_face[2]]) < -0.5, "{body}");
        }
    }

    #[test]
    fn tier3_install_updates_evaluator_field_and_paint_and_rejects_stale_key() {
        use makepad_csg_sdf::clay::QUANT_MAX;
        use makepad_csg_sdf::clay_regen::{execute_tier3_partial_replay, LocalBaseField};
        // A block with a pocket in its +x face, 9 mm along it from a red bump and a groove.
        let (mut model, mut eval, before) = setup(
            "let block = m.brep.box({size: [40mm 30mm 20mm]})\nlet slot = m.brep.box({size: [10mm 4mm 4mm] at: [18mm 9mm 0mm]})\nlet part = m.brep.subtract(block, slot)\nobject(part)",
        );
        let (_, _, on_face) = right_face(&before);
        apply(&mut model, &mut eval, &[stroke(StrokeOp::ClayAdd, Some([1.0, 0.0, 0.0]), 1.5, on_face, None)]);
        let sculpted = apply(&mut model, &mut eval, &[stroke(StrokeOp::ClayCarve, None, 0.8, [on_face[0], on_face[1] - 2.5, on_face[2]], None)]);
        assert!(sculpted.pending_clay_tier3.is_empty() && sculpted.clay_anchors == vec![Some(AnchorStatus::Bound)]);

        // The pocket moves under the bump: the clay is transferred, and a replay is asked for.
        let tier2_ev = apply(&mut model, &mut eval, &[set("slot.at.1", "1.5mm")]);
        let job = match &tier2_ev.pending_clay_tier3[..] {
            [job] => job.clone(),
            other => panic!("{} replays asked for", other.len()),
        };
        let tier2_key = tier2_ev.fields[0].as_ref().unwrap().key;
        assert_eq!((job.part_object.as_str(), job.tier2_shape_key), (tier2_ev.plate.parts[0].object.as_str(), tier2_key));
        let tier2 = island(&tier2_ev).clone();
        let local = LocalBaseField::build(&job.mesh, &tier2.to_canonical, ([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]));
        let (refined, dirty_sdf, _) = execute_tier3_partial_replay(&tier2, &local, &job.strokes, &job.plan, &|| false).expect("not cancelled");
        assert!(!dirty_sdf.is_empty(), "the replay moves the transferred field");
        let refined = Arc::new(refined);

        // A replay of another field is refused, and nothing changes.
        let mut wrong = tier2_key;
        wrong[0] ^= 1;
        assert!(eval.install_tier3_clay(&tier2_ev, &job.part_object, wrong, refined.clone()).is_none());
        assert!(eval.install_tier3_clay(&tier2_ev, "no such part", tier2_key, refined.clone()).is_none());
        let (_, same) = model.evaluate(&mut eval, None).unwrap();
        assert!(Arc::ptr_eq(island(&same), &tier2) && same.pending_clay_tier3.len() == 1, "the transferred island still waits");

        // The right one is taken: the field, its key and the paint read the refined island.
        let refined_ev = eval.install_tier3_clay(&tier2_ev, &job.part_object, tier2_key, refined.clone()).expect("the replay of the field it holds");
        assert!(refined_ev.pending_clay_tier3.is_empty());
        assert_ne!(refined_ev.fields[0].as_ref().unwrap().key, tier2_key);
        assert!(Arc::ptr_eq(island(&refined_ev), &refined));
        assert!(Arc::ptr_eq(&refined_ev.paint[0].as_ref().unwrap().clay.as_ref().expect("the bump is red").island, &refined));
        assert_ne!(slot_at(&refined_ev, [on_face[0] + 1.2, on_face[1] - 0.8, on_face[2]]), 0, "the bump's top prints red");
        assert_eq!(refined_ev.clay_anchors, vec![Some(AnchorStatus::Bound)]);
        assert!(refined_ev.changes[0] != crate::eval::PartChange::Same, "the slicer recuts the part");
        // The rest of the plate is the transfer's own.
        assert!(Arc::ptr_eq(&refined_ev.frames[0].local, &tier2_ev.frames[0].local) && refined_ev.content == tier2_ev.content);
        // Taken once: the same replay again is refused, and the next build starts from it.
        assert!(eval.install_tier3_clay(&refined_ev, &job.part_object, tier2_key, refined.clone()).is_none());
        let (_, next) = model.evaluate(&mut eval, None).unwrap();
        assert!(Arc::ptr_eq(island(&next), &refined) && next.pending_clay_tier3.is_empty());
        assert_eq!(next.fields[0].as_ref().unwrap().key, refined_ev.fields[0].as_ref().unwrap().key);

        // It is the log baked cold on the edited body, in the replayed bricks.
        let mut cold_eval = Evaluator::new(Machine::dual_nozzle_350(), Modelling::Exact);
        let (_, cold_ev) = model.evaluate(&mut cold_eval, None).unwrap();
        let cold = island(&cold_ev);
        assert!(cold_ev.pending_clay_tier3.is_empty() && !Arc::ptr_eq(cold, &refined));
        let voxel = |entry: &ClayBrickEntry, i: usize| match entry {
            ClayBrickEntry::Data(d) => i32::from(d.sdf[i]),
            ClayBrickEntry::Absent(makepad_csg_sdf::clay::AbsentBrick::SolidInterior) => -i32::from(QUANT_MAX),
            ClayBrickEntry::Absent(_) => i32::from(QUANT_MAX),
        };
        let (mut worst, mut worst_tier2) = (0, 0);
        for &b in &job.plan.replay_bricks {
            let (got, was, want) = (refined.bricks.get(b).unwrap(), tier2.bricks.get(b).unwrap(), cold.bricks.get(b).expect("the cold bake has the brick"));
            for i in 0..512 {
                worst = worst.max((voxel(got, i) - voxel(want, i)).abs());
                worst_tier2 = worst_tier2.max((voxel(was, i) - voxel(want, i)).abs());
            }
        }
        assert!(worst <= 2, "the installed field is {worst} units from the cold bake (the transfer was {worst_tier2})");
        assert!(worst_tier2 > 2, "the transfer alone was already the cold bake");
        let over_pocket = [on_face[0] + 0.7, on_face[1] + 0.5, on_face[2]];
        assert!(field_at(&refined_ev, over_pocket) < 0.0 && (field_at(&refined_ev, over_pocket) - field_at(&cold_ev, over_pocket)).abs() < 1e-3);
    }
}
