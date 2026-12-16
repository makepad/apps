//! Split-XR with a split-capable headset (`codecs::SPLIT_XR`, a Quest 3): the headset draws at
//! its own display rate what follows the hands, and the host leaves that out of the streamed
//! eyes. The host stays the one source of truth: every action still runs here, and every pose
//! the headset draws comes from here or from its own tracking.
//!
//! - The tips and the shapes (handles, gizmos, grab balls) with split, the wrist menu and the
//!   cards as compositor quads when the headset has them too ([`SplitMode`]). The components
//!   keep laying out and hit-testing here; only their painting moves.
//! - The wrist's presses and slider drags come back as card events ([`CardRoute`]). While the
//!   wrist is the headset's, the host menu never activates: a press acts once.
//! - A part a hand holds is drawn by the headset, anchored to that hand, and hidden from the
//!   eyes ([`Promotion`]). Its mesh goes once per content hash, warmed when a tip touches the
//!   part or it is selected. Let go, the headset keeps it where the host draws it for
//!   [`HANDOFF_S`] while the streamed picture of it catches up. The live slice and the
//!   printability markers keep drawing on the bed here.
//! - The rig's light as an L2 SH probe ([`light_probe`]).
//!
//! Split off (a legacy viewer, a handheld, the headset's Pure Stream switch) brings the host's
//! drawing back on the next frame.
//!
//! Per frame: one copy of the shape list and of the shown cards' rows (the server sends only
//! changes), one hash lookup per touched or held part and one matrix decomposition per held
//! part. Meshes are built, welded and compressed on the server's worker.

use fab::fab_sdf_tiles::draw::TileLight;
use fab_model::eval::{Evaluated, RenderMesh};
use fab_plate::PartMesh;
use makepad_widgets::*;
use makepad_xr_stream::xr::{LocalAnchor, LocalLightProbe, LocalMeshInstance, LocalMeshMaterial, LocalMeshPayload, LocalOverlayFrame, LocalUiEvent};
use makepad_xr_stream::XrServer;
use makepad_xr_ui::input::Buttons;
use makepad_xr_ui::remote_render::{anchor_pose, wire_pose};
use makepad_xr_ui::{Card, XrPanel, XrShapes, XrTips, XrWristMenu};
use std::collections::HashMap;
use std::sync::Arc;

/// The overlay's panels, the same every frame.
pub mod panel {
    pub const WRIST: u32 = 1;
    pub const READOUT: u32 = 2;
    pub const CHIP: u32 = 3;
    pub const STATUS: u32 = 4;
}

/// How long a let-go part stays the headset's, where the host draws it again (s): longer than
/// the stream takes to show the host's picture of it, so it never blinks out.
pub const HANDOFF_S: f64 = 0.15;
/// The held part's outline on the headset: Fab's grab halo.
const RIM: [f32; 4] = fab::handle_style::GRAB_HALO;
/// A printed part's look under the headset's light: plastic.
const ROUGHNESS: f32 = 0.6;
/// The headset copy's layout: a change of `payload` changes every content hash.
const PAYLOAD_FORMAT: u32 = 1;

/// What the headset draws itself this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplitMode {
    /// The tips, the shapes and the held parts.
    pub markers: bool,
    /// The wrist menu and the cards, as compositor quads.
    pub cards: bool,
}

/// What goes into a frame's overlay.
pub struct Overlay<'a> {
    pub tips: &'a XrTips,
    /// Each tip lit: it touches what it would take.
    pub touching: [bool; 2],
    pub shapes: &'a XrShapes,
    pub menu: &'a XrWristMenu,
    /// The frame's tracking, unfiltered (the wrist card's anchor).
    pub input: &'a XrState,
    /// The cards shown this frame: panel id, panel, where it stands.
    pub cards: [(u32, &'a XrPanel, Option<Card>); 3],
}

impl SplitMode {
    pub fn of(split_active: bool, multi_quad_active: bool) -> Self {
        Self { markers: split_active, cards: split_active && multi_quad_active }
    }

    /// What the eyes leave out.
    pub fn omit_flags(self) -> u32 {
        let mut flags = 0;
        if self.markers {
            flags |= LocalOverlayFrame::OMIT_TIPS | LocalOverlayFrame::OMIT_SHAPES;
        }
        if self.cards {
            flags |= LocalOverlayFrame::OMIT_PANELS | LocalOverlayFrame::OMIT_WRIST;
        }
        flags
    }

    /// Each component paints where this mode says: here again once the mode goes off.
    pub fn apply(self, tips: &mut XrTips, shapes: &mut XrShapes, menu: &mut XrWristMenu, cards: [&mut XrPanel; 3]) {
        tips.set_render_local_mode(self.markers);
        shapes.set_render_local_mode(self.markers);
        menu.set_render_local_mode(self.cards);
        for card in cards {
            card.set_render_local_mode(self.cards);
        }
    }

    /// The headset's wrist is the menu's one route: the host menu places and points (its
    /// hover keeps a press off the plate) but never activates.
    pub fn mute_host_menu(self, buttons: &mut Buttons) {
        if self.cards {
            buttons.claim(1);
        }
    }

    /// The frame's complete overlay: what this mode has the headset draw.
    pub fn overlay(self, o: &Overlay, time_s: f64) -> LocalOverlayFrame {
        let mut frame = LocalOverlayFrame { omit_flags: self.omit_flags(), time_s, ..Default::default() };
        if self.markers {
            frame.tips = o.tips.to_local_tips_state(o.touching);
            o.shapes.write_local_shapes(&mut frame.shapes);
        }
        if self.cards {
            frame.panels.extend(o.menu.to_local_quad_panel(panel::WRIST, o.input));
            for (id, ui, card) in o.cards {
                if let Some(card) = card {
                    frame.panels.push(ui.to_local_quad_panel(id, card.pose(), card.size));
                }
            }
        }
        frame
    }
}

/// What the headset's wrist asks for: a cell pressed, or a slider moved (in its 0..1 range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardInput {
    Press(u32),
    Slide { id: u32, value: f32, ended: bool },
}

/// The headset's wrist events as menu input, one route per control: a button, an entry or a
/// toggle acts on its PRESS (Fab's toggles act on press, as the host menu's do; the TOGGLE that
/// follows is the same press), a slider on each SLIDER and on its RELEASE. Per hand it keeps the
/// hovered cell and the captured one, what the headset shows: a hovered wrist keeps the hand's
/// press off the plate, and a captured slider holds the hand.
#[derive(Clone, Debug, Default)]
pub struct CardRoute {
    hover: [Option<u32>; 2],
    capture: [Option<u32>; 2],
}

impl CardRoute {
    pub fn route(&mut self, events: &[LocalUiEvent], is_slider: impl Fn(u32) -> bool, out: &mut Vec<CardInput>) {
        for e in events.iter().filter(|e| e.panel_id == panel::WRIST) {
            let (hand, id) = ((e.hand & 1) as usize, e.action_id);
            match e.kind {
                LocalUiEvent::HOVER if e.value > 0.5 => self.hover[hand] = Some(id),
                LocalUiEvent::HOVER => {
                    if self.hover[hand] == Some(id) {
                        self.hover[hand] = None;
                    }
                }
                LocalUiEvent::PRESS => {
                    self.capture[hand] = Some(id);
                    if !is_slider(id) {
                        out.push(CardInput::Press(id));
                    }
                }
                LocalUiEvent::SLIDER => out.push(CardInput::Slide { id, value: e.value, ended: false }),
                LocalUiEvent::RELEASE => {
                    self.capture[hand] = None;
                    if is_slider(id) {
                        out.push(CardInput::Slide { id, value: e.value, ended: true });
                    }
                }
                _ => {}
            }
        }
    }

    pub fn hover(&self, hand: usize) -> Option<u32> {
        self.hover[hand & 1]
    }

    pub fn captured(&self, hand: usize) -> bool {
        self.capture[hand & 1].is_some()
    }
}

/// The slider's value (0..1) as one of `layers` layers.
pub fn layer_at(value: f32, layers: usize) -> usize {
    (value.clamp(0.0, 1.0) * layers.saturating_sub(1) as f32).round() as usize
}

/// Layer `layer` of `layers` as the slider's value.
pub fn layer_value(layer: usize, layers: usize) -> f32 {
    if layers > 1 { layer as f32 / (layers - 1) as f32 } else { 0.0 }
}

/// A part a hand holds, as the edit or the sim has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    pub part: usize,
    /// 0 left, 1 right.
    pub hand: usize,
    /// It moves with that hand as one (a grab or a carry, not a dangle).
    pub rigid: bool,
}

/// A part's copy on the headset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalMesh {
    /// Its content hash.
    pub mesh: u64,
    /// Its instance, the same across plate rebuilds.
    pub instance: u64,
    /// The mesh's origin in the part's drawn frame (metres, Y up).
    pub origin: Vec3f,
}

/// Gives the headset a part's mesh.
pub trait MeshHost {
    /// Part `part`'s mesh on its way to the headset (sent once per content hash), or None when
    /// the part has none the headset can draw (a field, links, a part left off the plate).
    fn ensure(&mut self, part: usize) -> Option<LocalMesh>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Local {
    part: usize,
    mesh: LocalMesh,
    hand: usize,
    rigid: bool,
}

/// The held parts the headset draws.
#[derive(Default)]
pub struct Promotion {
    /// Held this frame: the headset's, hidden from the eyes.
    held: Vec<Local>,
    next: Vec<Local>,
    /// Let go: still drawn by the headset, in the room where the host draws it again, until the
    /// time given.
    handoff: Vec<(Local, f64)>,
    /// The shown parts' model -> room matrices and tints, as the host last drew them.
    rooms: Vec<(usize, Mat4f, Vec4f)>,
}

impl Promotion {
    /// One frame at `now` (s). `active`: the headset draws local meshes; off, every part is the
    /// host's again. `touched`: parts a tip touches or the selection, warmed so a grab finds
    /// the mesh there. True when the parts hidden from the eyes changed.
    pub fn step(&mut self, active: bool, touched: impl IntoIterator<Item = usize>, holds: &[Hold], host: &mut dyn MeshHost, now: f64) -> bool {
        if !active {
            let changed = !self.held.is_empty();
            self.held.clear();
            self.handoff.clear();
            self.rooms.clear();
            return changed;
        }
        for part in touched {
            host.ensure(part);
        }
        let mut next = std::mem::take(&mut self.next);
        next.clear();
        for h in holds {
            // the second hand on a held part: neither carries it alone
            if let Some(l) = next.iter_mut().find(|l| l.part == h.part) {
                l.rigid = false;
                continue;
            }
            if let Some(mesh) = host.ensure(h.part) {
                next.push(Local { part: h.part, mesh, hand: h.hand, rigid: h.rigid });
            }
        }
        for l in &self.held {
            if !next.iter().any(|n| n.part == l.part) {
                self.handoff.push((*l, now + HANDOFF_S));
            }
        }
        self.handoff.retain(|(l, until)| *until > now && !next.iter().any(|n| n.part == l.part));
        let changed = self.held.len() != next.len() || self.held.iter().zip(&next).any(|(a, b)| a.part != b.part);
        self.next = std::mem::replace(&mut self.held, next);
        changed
    }

    /// The host leaves the part out of the eyes.
    pub fn hidden(&self, part: usize) -> bool {
        self.held.iter().any(|l| l.part == part)
    }

    /// The headset draws the part (held or handed back): `capture` where the host has it.
    pub fn tracks(&self, part: usize) -> bool {
        self.hidden(part) || self.handoff.iter().any(|(l, _)| l.part == part)
    }

    /// The model list is being rebuilt: the matrices captured next replace these.
    pub fn begin_capture(&mut self) {
        self.rooms.clear();
    }

    /// Where the host draws a tracked part: its model -> room matrix and tint.
    pub fn capture(&mut self, part: usize, model: Mat4f, tint: Vec4f) {
        self.rooms.push((part, model, tint));
    }

    /// The hidden parts' model -> room matrices.
    pub fn hidden_rooms(&self) -> impl Iterator<Item = (usize, Mat4f)> + '_ {
        self.rooms.iter().filter(|(p, ..)| self.hidden(*p)).map(|(p, m, _)| (*p, *m))
    }

    /// The instances to send (the complete set): a held part anchored to the hand that holds it
    /// with its offset in that hand (in the room when two hands or a loose hold have it, or the
    /// hand is lost), a handed-back part in the room. `anchor`: a hand's anchor and its pose.
    pub fn instances(&self, anchor: impl Fn(usize) -> Option<(LocalAnchor, Pose)>) -> Vec<LocalMeshInstance> {
        let room = |part: usize| self.rooms.iter().find(|(p, ..)| *p == part);
        let held = self.held.iter().filter_map(|l| {
            let at = if l.rigid { anchor(l.hand) } else { None };
            instance(l, room(l.part)?, at, true)
        });
        let handed = self.handoff.iter().filter_map(|(l, _)| instance(l, room(l.part)?, None, false));
        held.chain(handed).collect()
    }
}

fn instance(l: &Local, &(_, model, tint): &(usize, Mat4f, Vec4f), anchor: Option<(LocalAnchor, Pose)>, held: bool) -> Option<LocalMeshInstance> {
    let (pose, scale) = similarity(&model, l.mesh.origin)?;
    let (anchor, local) = match anchor {
        Some((anchor, at)) => (anchor, Pose::multiply(&at.invert(), &pose)),
        None => (LocalAnchor::Room, pose),
    };
    let mut flags = LocalMeshInstance::OCCLUDE_PC_DEPTH | LocalMeshInstance::OCCLUDE_ENV_DEPTH;
    if anchor != LocalAnchor::Room {
        flags |= LocalMeshInstance::GRAB_PREDICTED;
    }
    Some(LocalMeshInstance {
        instance_id: l.mesh.instance, mesh_id: l.mesh.mesh, anchor, local_pose: wire_pose(local), scale: [scale; 3],
        authoritative_room_pose: wire_pose(pose), tint: [tint.x, tint.y, tint.z, tint.w],
        rim_glow: if held { RIM } else { [0.0; 4] }, flags,
    })
}

/// A turn, a uniform scale and a shift (the host's model matrices) as the pose of `origin` and
/// the scale; None for a collapsed matrix.
fn similarity(m: &Mat4f, origin: Vec3f) -> Option<(Pose, f32)> {
    let axis = |k: usize| vec3f(m.v[k * 4], m.v[k * 4 + 1], m.v[k * 4 + 2]);
    let scale = axis(0).length();
    if !(scale > 1e-9 && scale.is_finite()) {
        return None;
    }
    let at = m.transform_vec4(vec4(origin.x, origin.y, origin.z, 1.0));
    let pose = Pose::new(Quat::look_rotation(axis(2), axis(1)), vec3f(at.x, at.y, at.z));
    pose.is_finite().then_some((pose, scale))
}

/// Where the headset holds a part in `hand` (0 left, 1 right): a controller's grip, else the
/// tracked palm, as it resolves the same anchor from its own tracking.
pub fn hand_anchor(state: &XrState, hand: usize) -> Option<(LocalAnchor, Pose)> {
    let anchor = match (hand & 1, state.controllers()[hand & 1].active()) {
        (0, true) => LocalAnchor::ControllerLeft,
        (0, false) => LocalAnchor::HandLeft,
        (_, true) => LocalAnchor::ControllerRight,
        (_, false) => LocalAnchor::HandRight,
    };
    anchor_pose(anchor, state).map(|pose| (anchor, pose))
}

/// The plate's meshes as the headset has them, by content hash: a part's local mesh (the
/// evaluator keeps an unchanged part's, so a moved part keeps its hash and the headset its copy)
/// and its colour.
#[derive(Default)]
pub struct MeshIds {
    known: Vec<KnownMesh>,
}

struct KnownMesh {
    mesh: Arc<PartMesh>,
    color: [u32; 4],
    id: u64,
    /// Its box's centre (printer mm, the local frame).
    center: [f64; 3],
}

impl MeshIds {
    /// The content hash and box centre of `mesh` in `color`, hashed once per mesh.
    pub fn of(&mut self, mesh: &Arc<PartMesh>, color: [f32; 4]) -> (u64, [f64; 3]) {
        let color = color.map(f32::to_bits);
        if let Some(k) = self.known.iter().find(|k| Arc::ptr_eq(&k.mesh, mesh) && k.color == color) {
            return (k.id, k.center);
        }
        let (id, center) = (content_id(mesh, color), mesh.bounds().center());
        self.known.push(KnownMesh { mesh: mesh.clone(), color, id, center });
        (id, center)
    }

    /// Forgets the meshes no part of `ev` has: their ids, for the headset to drop.
    pub fn retain(&mut self, ev: &Evaluated) -> Vec<u64> {
        let mut gone = Vec::new();
        self.known.retain(|k| {
            let kept = ev.frames.iter().any(|f| Arc::ptr_eq(&f.local, &k.mesh));
            if !kept {
                gone.push(k.id);
            }
            kept
        });
        gone.retain(|id| !self.known.iter().any(|k| k.id == *id));
        gone
    }
}

fn content_id(mesh: &PartMesh, color: [u32; 4]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_u32(PAYLOAD_FORMAT);
    color.iter().for_each(|c| h.write_u32(*c));
    h.write_usize(mesh.positions.len());
    mesh.positions.iter().flatten().for_each(|v| h.write_u64(v.to_bits()));
    mesh.triangles.iter().flatten().for_each(|v| h.write_u32(*v));
    h.finish()
}

/// A part's instance id: its object's name hashed (FNV-1a), the same across rebuilds.
fn instance_id(object: &str) -> u64 {
    object.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Printer mm (Z up) to the drawn frame (metres, Y up).
fn world_of(p: [f64; 3]) -> Vec3f {
    vec3f((p[0] * 0.001) as f32, (p[2] * 0.001) as f32, (-p[1] * 0.001) as f32)
}

/// A display mesh as the headset's: about `center` (printer mm, as placed), in the part's drawn
/// frame (metres, Y up), the corners that agree in position and normal shared, in `color`.
pub fn payload(rm: &RenderMesh, center: [f64; 3], color: [f32; 4]) -> LocalMeshPayload {
    let mut out = LocalMeshPayload {
        materials: vec![LocalMeshMaterial { albedo_rgba: color, metallic: 0.0, roughness: ROUGHNESS, ..Default::default() }],
        ..Default::default()
    };
    let mut shared: HashMap<[u32; 6], u32> = HashMap::with_capacity(rm.positions.len() / 2);
    for t in rm.indices.chunks_exact(3).filter(|t| t.iter().all(|&i| (i as usize) < rm.positions.len())) {
        for &i in t {
            let (p, n) = (rm.positions[i as usize], rm.normals.get(i as usize));
            let at = world_of(std::array::from_fn(|k| p[k] as f64 - center[k]));
            let n = n.map_or(vec3f(0.0, 1.0, 0.0), |n| vec3f(n[0], n[2], -n[1]));
            let n = if n.length() > 1e-12 && n.is_finite() { n.normalize() } else { vec3f(0.0, 1.0, 0.0) };
            let key = [at.x, at.y, at.z, n.x, n.y, n.z].map(f32::to_bits);
            let k = *shared.entry(key).or_insert_with(|| {
                out.positions.push([at.x, at.y, at.z]);
                out.normals.push([n.x, n.y, n.z]);
                out.positions.len() as u32 - 1
            });
            out.indices.push(k);
        }
    }
    out
}

/// The plate's parts as headset meshes, through the server.
pub struct PlateMeshes<'a> {
    pub server: Option<&'a XrServer>,
    pub ev: &'a Arc<Evaluated>,
    /// The plate's parts, in placed order.
    pub objects: &'a [String],
    /// The parts drawn as fields: no mesh shows, none to hand over.
    pub fields: &'a [String],
    pub ids: &'a mut MeshIds,
}

impl MeshHost for PlateMeshes<'_> {
    fn ensure(&mut self, part: usize) -> Option<LocalMesh> {
        let server = self.server?;
        let ev = self.ev;
        let (frame, rm, object) = (ev.frames.get(part)?, ev.render.get(part)?, self.objects.get(part)?);
        if rm.indices.is_empty() || self.fields.contains(object) || ev.weaves.iter().any(|w| w.part == part) || ev.plate.parts.get(part)?.object != *object {
            return None;
        }
        let color = ev.plate.parts[part].color;
        let (mesh, center) = self.ids.of(&frame.local, color);
        let placed: [f64; 3] = std::array::from_fn(|k| center[k] + frame.offset[k]);
        let ev = ev.clone();
        server.ensure_local_mesh(mesh, move || payload(&ev.render[part], placed, color));
        Some(LocalMesh { mesh, instance: instance_id(object), origin: world_of(placed) })
    }
}

/// Fab's rig (`TileLight`) as the headset's probe: the hemisphere fill as L2 SH, the sun apart.
///
/// `sh_l2` holds the fill a Lambertian surface shows per unit albedo (irradiance over pi, the
/// rig's display units) in the real SH basis over room directions, ordered Y00, Y1-1, Y10, Y11,
/// Y2-2, Y2-1, Y20, Y21, Y22: diffuse = albedo * (sum sh_l2[k] Y_k(n) + sun_color *
/// max(n . sun_dir, 0)), never below albedo * ambient_floor, times exposure. The rig's
/// hemisphere is linear in the normal, so its L2 terms are zero and the fill is exact.
pub fn light_probe(light: &TileLight) -> LocalLightProbe {
    const Y0: f32 = 0.282_094_8;
    const Y1: f32 = 0.488_602_5;
    let up = vec3f(light.up[0], light.up[1], light.up[2]);
    let up = if up.length() > 1e-6 { up.normalize() } else { vec3f(0.0, 1.0, 0.0) };
    let sun = vec3f(light.dir[0], light.dir[1], light.dir[2]);
    let sun = if sun.length() > 1e-6 { sun.normalize() } else { up };
    let mut sh_l2 = [[0.0; 3]; 9];
    for c in 0..3 {
        // mix(ground, sky, n.up * 0.5 + 0.5) = mean + half * (n . up)
        let (mean, half) = ((light.sky[c] + light.ground[c]) * 0.5, (light.sky[c] - light.ground[c]) * 0.5);
        sh_l2[0][c] = mean / Y0;
        sh_l2[1][c] = half * up.y / Y1;
        sh_l2[2][c] = half * up.z / Y1;
        sh_l2[3][c] = half * up.x / Y1;
    }
    LocalLightProbe {
        sh_l2,
        sun_dir: [sun.x, sun.y, sun.z],
        sun_color: light.color,
        ambient_floor: std::array::from_fn(|c| light.sky[c].min(light.ground[c]).max(0.0)),
        exposure: light.exposure,
    }
}

/// What a headset widget keeps for split rendering.
#[derive(Default)]
pub struct Split {
    pub mode: SplitMode,
    /// The last frame's tracking, unfiltered: the wrist card's and the hands' anchors.
    pub input: Box<XrState>,
    pub route: CardRoute,
    /// The wrist's presses and drags from the headset, applied in the frame's step.
    pub inputs: Vec<CardInput>,
    pub promotion: Promotion,
    pub meshes: MeshIds,
}

impl Split {
    /// The headset's card events since the last frame: routed while the wrist is the headset's.
    /// `shown`: the wrist shows; closed, no hand is on it whatever came last.
    pub fn take_events(&mut self, events: &[LocalUiEvent], is_slider: impl Fn(u32) -> bool, shown: bool) {
        if !self.mode.cards {
            self.route = CardRoute::default();
            self.inputs.clear();
            return;
        }
        self.route.route(events, is_slider, &mut self.inputs);
        if !shown {
            self.route = CardRoute::default();
        }
    }

    /// A hand busy on the headset's wrist (a slider it holds).
    pub fn captured(&self) -> [bool; 2] {
        [self.route.captured(0), self.route.captured(1)]
    }
}

#[cfg(test)]
mod tests {
    use super::super::item;
    use super::*;
    use makepad_widgets::makepad_draw::cx_draw::CxDraw;
    use makepad_widgets::makepad_platform::event::xr::XrController;
    use makepad_widgets::test_cx;
    use makepad_xr_ui::{Height, Tone, Width, XrShapeStyle};

    fn register(vm: &mut ScriptVm) {
        makepad_widgets::script_mod(vm);
        makepad_xr_ui::script_mod(vm);
    }

    /// Paints `panel` in a pass, as the XR pass does: whether it made its picture.
    fn paints(cx: &mut Cx, panel: &mut XrPanel) -> bool {
        let pass = DrawPass::new(cx);
        pass.set_size(cx, dvec2(512.0, 512.0));
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(cx, &event);
        let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass, Some(1.0));
        panel.render(&mut cx2d);
        cx2d.end_pass(&pass);
        panel.texture().is_some()
    }

    fn controllers() -> XrState {
        let mut s = XrState::default();
        s.head_pose.orientation = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };
        for c in [&mut s.left_controller, &mut s.right_controller] {
            c.buttons = XrController::ACTIVE;
            c.grip_pose.orientation = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };
            c.aim_pose.orientation = c.grip_pose.orientation;
        }
        s.left_controller.grip_pose.position = vec3f(-0.15, -0.25, -0.5);
        s.right_controller.grip_pose.position = vec3f(0.3, -0.3, -0.4);
        s.right_controller.aim_pose.position = vec3f(0.3, -0.3, -0.45);
        s
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn the_overlay_omits_what_the_headset_draws_and_a_fallback_paints_it_here_again() {
        let _cx = crate::cx_shared();
        test_cx::on_test_cx(|| {
            let mut cx = test_cx::checkout_test_cx(register);
            let (mut tips, mut shapes, mut menu, mut readout, mut chip, mut status) = cx.with_vm(|vm| {
                (XrTips::script_new_with_default(vm), XrShapes::script_new_with_default(vm), XrWristMenu::script_new_with_default(vm),
                    XrPanel::script_new_with_default(vm), XrPanel::script_new_with_default(vm), XrPanel::script_new_with_default(vm))
            });
            menu.panel.set(1, |r| {
                r.row(Height::Fixed(44.0)).toggle(item::WORKSPACE, "Design", true, Width::FILL);
                r.row(Height::Fixed(52.0)).text("Layer", Tone::Meta, Width::Fixed(96.0)).slider(item::LAYER, 0.5, Width::FILL);
            });
            readout.set(1, |r| {
                r.row(Height::Fixed(52.0)).text("Layer 4 / 9", Tone::Normal, Width::FILL);
            });
            let style = XrShapeStyle { color: vec4(1.0, 0.6, 0.2, 1.0), outline: vec4(1.0, 1.0, 1.0, 1.0), outline_px: 1.0 };
            shapes.sphere(vec3f(0.0, 1.0, -0.5), 0.01, style);
            shapes.ring(vec3f(0.0, 1.0, -0.5), vec3f(0.0, 0.0, 1.0), 0.02, 0.002, style);
            let state = controllers();
            tips.set_input(&state);
            menu.open = true;
            menu.step(&state, &Buttons::default(), 0.0);
            let card = Card::facing(vec3f(0.1, 1.2, -0.4), vec3f(0.0, 1.6, 0.0), readout.size());
            let frame = |mode: SplitMode, tips: &XrTips, shapes: &XrShapes, menu: &XrWristMenu, readout: &XrPanel, chip: &XrPanel, status: &XrPanel| {
                let o = Overlay {
                    tips, touching: [false, true], shapes, menu, input: &state,
                    cards: [(panel::READOUT, readout, Some(card)), (panel::CHIP, chip, None), (panel::STATUS, status, None)],
                };
                mode.overlay(&o, 1.0)
            };

            // a Quest with split and quads: everything that follows the hands is its
            let mode = SplitMode::of(true, true);
            mode.apply(&mut tips, &mut shapes, &mut menu, [&mut readout, &mut chip, &mut status]);
            let all = frame(mode, &tips, &shapes, &menu, &readout, &chip, &status);
            assert_eq!(all.omit_flags, LocalOverlayFrame::OMIT_TIPS | LocalOverlayFrame::OMIT_SHAPES | LocalOverlayFrame::OMIT_PANELS | LocalOverlayFrame::OMIT_WRIST);
            assert!(all.tips.enabled && all.tips.touching == [false, true] && all.tips.controllers == [true, true]);
            assert_eq!(all.shapes, shapes.to_local_shapes());
            assert_eq!(all.shapes.len(), 2);
            assert_eq!(all.panels.iter().map(|p| p.panel_id).collect::<Vec<_>>(), [panel::WRIST, panel::READOUT], "the cards not shown stay out");
            let wrist = &all.panels[0];
            assert_eq!(wrist.anchor, LocalAnchor::ControllerLeft, "the wrist follows the headset's own grip");
            let cells: Vec<_> = wrist.rows.iter().flat_map(|r| &r.cells).map(|c| c.action_id).collect();
            assert!(cells.contains(&item::WORKSPACE) && cells.contains(&item::LAYER), "the wrist keeps its action ids: {cells:?}");
            assert_eq!(all.panels[1].pose, wire_pose(card.pose()));
            assert!(!paints(&mut cx, &mut readout), "a card the headset draws is not painted into the eyes");

            // split without quads (a headset with no spare layers): the cards come back here
            let mode = SplitMode::of(true, false);
            mode.apply(&mut tips, &mut shapes, &mut menu, [&mut readout, &mut chip, &mut status]);
            let markers = frame(mode, &tips, &shapes, &menu, &readout, &chip, &status);
            assert_eq!(markers.omit_flags, LocalOverlayFrame::OMIT_TIPS | LocalOverlayFrame::OMIT_SHAPES);
            assert!(markers.panels.is_empty() && markers.shapes.len() == 2);
            assert!(paints(&mut cx, &mut readout), "the readout paints into the eyes again");

            // split off (Pure Stream, a legacy viewer): the host draws all of it
            let mode = SplitMode::of(false, true);
            assert_eq!(mode, SplitMode::default());
            assert_eq!(mode.omit_flags(), 0);
            mode.apply(&mut tips, &mut shapes, &mut menu, [&mut readout, &mut chip, &mut status]);
            assert!(paints(&mut cx, &mut menu.panel), "the wrist menu paints into the eyes again");
            let none = frame(mode, &tips, &shapes, &menu, &readout, &chip, &status);
            assert!(!none.tips.enabled && none.shapes.is_empty() && none.panels.is_empty());
        });
    }

    #[test]
    fn a_wrist_the_headset_draws_is_the_one_route_for_its_presses() {
        let _cx = crate::cx_shared();
        test_cx::on_test_cx(|| {
            let mut cx = test_cx::checkout_test_cx(register);
            let mut menu = cx.with_vm(|vm| XrWristMenu::script_new_with_default(vm));
            menu.panel.set(1, |r| {
                r.row(Height::Fill).toggle(item::WORKSPACE, "Design", false, Width::FILL);
            });
            menu.open = true;
            let mut buttons = Buttons::default();
            let mut presses = |menu: &mut XrWristMenu, mode: SplitMode| {
                let mut pressed = 0;
                for (k, trigger) in [0.0, 1.0, 0.0, 1.0, 0.0].into_iter().enumerate() {
                    let mut state = controllers();
                    // the right aim on the cell from in front of the card, the trigger as given
                    if let (Some(card), Some(uv)) = (menu.card(), menu.panel.cell_uv(item::WORKSPACE)) {
                        let on = card.center + card.right * ((uv.x - 0.5) * card.size.x) + card.up * ((0.5 - uv.y) * card.size.y);
                        let r = &mut state.right_controller;
                        r.aim_pose = Pose::new(Quat::look_rotation(card.normal, card.up), on + card.normal * 0.15);
                        r.grip_pose = r.aim_pose;
                        r.trigger = trigger;
                    }
                    buttons.step(&state);
                    let mut step = menu.prepare(&state, &buttons, k as f64);
                    mode.mute_host_menu(&mut buttons);
                    menu.interact(&state, &buttons, &mut step);
                    pressed += step.pressed.is_some() as usize;
                    if k > 0 {
                        assert_eq!(step.hover, Some(item::WORKSPACE), "the host still points: its hover keeps the press off the plate");
                    }
                }
                pressed
            };
            assert_eq!(presses(&mut menu, SplitMode::of(true, false)), 2, "a host-drawn wrist takes its presses");
            assert_eq!(presses(&mut menu, SplitMode::of(true, true)), 0, "the headset's wrist events are the only route");
        });
    }

    #[test]
    fn card_events_reach_workspace_slider_and_monitor_once_each() {
        use fab::print::{PrintAction, PrintState, PrinterChoice, PrinterControl};
        use fab_printer_link::{ConnectionStatus, PrinterState, Snapshot};
        let ev = |kind, action_id, value| LocalUiEvent { panel_id: panel::WRIST, action_id, kind, value, hand: 1 };
        let ws = item::WORKSPACE + 2;
        // as the headset's renderer sends them: a toggle, a button, a slider drag
        let events = [
            ev(LocalUiEvent::HOVER, ws, 1.0), ev(LocalUiEvent::PRESS, ws, 1.0), ev(LocalUiEvent::TOGGLE, ws, 1.0), ev(LocalUiEvent::RELEASE, ws, 1.0),
            ev(LocalUiEvent::HOVER, ws, 0.0), ev(LocalUiEvent::HOVER, item::PRINTER_PAUSE, 1.0),
            ev(LocalUiEvent::PRESS, item::PRINTER_PAUSE, 1.0), ev(LocalUiEvent::RELEASE, item::PRINTER_PAUSE, 0.0),
            ev(LocalUiEvent::HOVER, item::LAYER, 1.0), ev(LocalUiEvent::PRESS, item::LAYER, 1.0),
            ev(LocalUiEvent::SLIDER, item::LAYER, 0.25), ev(LocalUiEvent::SLIDER, item::LAYER, 0.5), ev(LocalUiEvent::RELEASE, item::LAYER, 0.5),
            // a card without controls
            LocalUiEvent { panel_id: panel::READOUT, action_id: 3, kind: LocalUiEvent::PRESS, value: 1.0, hand: 1 },
        ];
        let is_slider = |id| id == item::LAYER;
        let mut split = Split::default();
        split.take_events(&events, is_slider, true);
        assert!(split.inputs.is_empty(), "a wrist the host draws takes no headset events");
        split.mode = SplitMode::of(true, true);
        let mut inputs = Vec::new();
        for (k, e) in events.iter().enumerate() {
            split.route.route(std::slice::from_ref(e), is_slider, &mut inputs);
            match k {
                0 => assert_eq!(split.route.hover(1), Some(ws)),
                9 => assert!(split.route.captured(1) && split.captured() == [false, true], "a held slider holds the hand"),
                12 => assert!(!split.route.captured(1) && split.route.hover(1) == Some(item::LAYER)),
                _ => {}
            }
        }
        assert_eq!(inputs, [
            CardInput::Press(ws),
            CardInput::Press(item::PRINTER_PAUSE),
            CardInput::Slide { id: item::LAYER, value: 0.25, ended: false },
            CardInput::Slide { id: item::LAYER, value: 0.5, ended: false },
            CardInput::Slide { id: item::LAYER, value: 0.5, ended: true },
        ], "each press once, the toggle's TOGGLE and RELEASE adding none");
        split.inputs.clear();
        split.take_events(&events, is_slider, true);
        assert_eq!(split.inputs, inputs, "the split widget routes the same");
        // the wrist closes under a hovering hand: its last press still acts, the hand is free
        split.inputs.clear();
        split.take_events(&events[..2], is_slider, false);
        assert_eq!(split.inputs, [CardInput::Press(ws)]);
        assert_eq!((split.route.hover(1), split.captured()), (None, [false; 2]));

        // what the monitor's press does in Fab: the shown printer's Pause, its one action
        let mut p = PrintState::default();
        p.links.picked = PrinterChoice::Real("fixture".into());
        p.printers.set(&p.links.picked, 1, Arc::new(Snapshot {
            status: ConnectionStatus::Connected,
            state: Arc::new(PrinterState { gcode_state: Some("RUNNING".into()), ..Default::default() }),
            ..Default::default()
        }));
        let shown = super::super::MonitorControls::shown(&p).expect("a running print shows its controls");
        assert!(matches!(shown.action(item::PRINTER_PAUSE), Some(PrintAction::PrinterControl(_, PrinterControl::Pause))));
        assert!(shown.action(ws).is_none() && shown.action(item::LAYER).is_none(), "a workspace or the layer is no printer action");
        assert_eq!((layer_at(0.25, 9), layer_at(0.5, 9), layer_at(1.0, 9), layer_at(0.7, 1)), (2, 4, 8, 0));
        assert_eq!(layer_at(layer_value(5, 9), 9), 5);
    }

    struct Host {
        /// Per part: its mesh (content hash, instance), or none to show.
        meshes: Vec<Option<(u64, u64)>>,
        asked: Vec<usize>,
    }

    impl MeshHost for Host {
        fn ensure(&mut self, part: usize) -> Option<LocalMesh> {
            self.asked.push(part);
            let (mesh, instance) = self.meshes.get(part).copied().flatten()?;
            Some(LocalMesh { mesh, instance, origin: vec3f(0.0, 0.01, 0.0) })
        }
    }

    #[test]
    fn a_grabbed_part_goes_to_the_hand_and_comes_back_on_release() {
        let mut host = Host { meshes: vec![Some((0xa11ce, 7)), None], asked: Vec::new() };
        let mut p = Promotion::default();
        // where the host draws part 0: turned 30 degrees about up, at half size, on the desk
        let turn = Quat::from_axis_angle(vec3f(0.0, 1.0, 0.0), 30f32.to_radians());
        let mut model = Pose::new(turn, vec3f(0.1, 0.9, -0.4)).to_mat4();
        for k in 0..12 {
            model.v[k] *= 0.5;
        }
        let tint = vec4(1.25, 1.25, 1.05, 1.0);
        let grip = Pose::new(Quat::from_axis_angle(vec3f(1.0, 0.0, 0.0), 0.4), vec3f(0.12, 0.95, -0.35));
        let anchor = |hand: usize| (hand == 1).then_some((LocalAnchor::ControllerRight, grip));

        // a tip on the part: its mesh warms, nothing changes hands
        assert!(!p.step(true, [0], &[], &mut host, 0.0));
        assert_eq!(host.asked, [0], "the touched part's mesh goes ahead of the grab");
        assert!(!p.tracks(0) && p.instances(anchor).is_empty());

        // the right hand takes it (and the left a part with no mesh to show)
        let holds = [Hold { part: 0, hand: 1, rigid: true }, Hold { part: 1, hand: 0, rigid: true }];
        assert!(p.step(true, [0], &holds, &mut host, 0.1), "the eyes lose the held part");
        assert!(p.hidden(0) && p.tracks(0));
        assert!(!p.hidden(1), "a part the headset cannot draw stays the host's");
        p.begin_capture();
        p.capture(0, model, tint);
        assert_eq!(p.hidden_rooms().collect::<Vec<_>>(), [(0, model)]);
        let held = p.instances(anchor);
        assert_eq!(held.len(), 1);
        let i = held[0];
        assert_eq!((i.instance_id, i.mesh_id, i.anchor), (7, 0xa11ce, LocalAnchor::ControllerRight));
        let wanted = LocalMeshInstance::GRAB_PREDICTED | LocalMeshInstance::OCCLUDE_PC_DEPTH | LocalMeshInstance::OCCLUDE_ENV_DEPTH;
        assert_eq!(i.flags, wanted);
        assert!(i.rim_glow[3] > 0.0 && i.rim_glow[3] < 1.0, "a translucent accent rim");
        assert!(i.scale.iter().all(|s| close(*s, 0.5)));
        assert_eq!(i.tint, [1.25, 1.25, 1.05, 1.0]);
        // the hand's pose with the offset is where the host draws it
        let local = Pose::new(Quat { x: i.local_pose[3], y: i.local_pose[4], z: i.local_pose[5], w: i.local_pose[6] }, vec3f(i.local_pose[0], i.local_pose[1], i.local_pose[2]));
        let room = Pose::multiply(&grip, &local);
        let origin = model.transform_vec4(vec4(0.0, 0.01, 0.0, 1.0));
        assert!(close(room.position.x, origin.x) && close(room.position.y, origin.y) && close(room.position.z, origin.z), "{room:?}");
        assert_eq!(i.authoritative_room_pose[..3], [origin.x, origin.y, origin.z]);
        let axis = room.orientation.rotate_vec3(&vec3f(1.0, 0.0, 0.0));
        let want = turn.rotate_vec3(&vec3f(1.0, 0.0, 0.0));
        assert!(close(axis.x, want.x) && close(axis.y, want.y) && close(axis.z, want.z), "{axis:?} {want:?}");
        assert!(!p.step(true, [0], &holds, &mut host, 0.2), "holding on changes nothing");

        // let go: the host draws it again at once, the headset's copy stays in the room a moment
        assert!(p.step(true, [], &[], &mut host, 0.3));
        assert!(!p.hidden(0) && p.tracks(0));
        let handed = p.instances(anchor);
        assert_eq!(handed.len(), 1);
        assert_eq!((handed[0].anchor, handed[0].flags & LocalMeshInstance::GRAB_PREDICTED, handed[0].rim_glow), (LocalAnchor::Room, 0, [0.0; 4]));
        assert_eq!(handed[0].local_pose, handed[0].authoritative_room_pose);
        assert!(!p.step(true, [], &[], &mut host, 0.3 + HANDOFF_S + 0.01));
        assert!(!p.tracks(0) && p.instances(anchor).is_empty(), "then the instance set is empty");

        // two hands on it: in the room, no hand's prediction
        let two = [Hold { part: 0, hand: 0, rigid: true }, Hold { part: 0, hand: 1, rigid: true }];
        assert!(p.step(true, [], &two, &mut host, 1.0));
        p.begin_capture();
        p.capture(0, model, tint);
        let both = p.instances(anchor);
        assert_eq!((both.len(), both[0].anchor, both[0].flags & LocalMeshInstance::GRAB_PREDICTED), (1, LocalAnchor::Room, 0));

        // split off mid-grab: the host's again, nothing left to send
        assert!(p.step(false, [], &two, &mut host, 1.1));
        assert!(!p.hidden(0) && !p.tracks(0) && p.instances(anchor).is_empty());
    }

    #[test]
    fn the_hand_anchor_is_the_one_the_headset_resolves() {
        let mut s = controllers();
        let (anchor, pose) = hand_anchor(&s, 1).unwrap();
        assert_eq!((anchor, pose), (LocalAnchor::ControllerRight, s.right_controller.grip_pose));
        assert_eq!(anchor_pose(anchor, &s), Some(pose));
        s.right_controller.buttons = 0;
        assert_eq!(hand_anchor(&s, 1), None, "no controller and no tracked palm: no anchor");
        assert_eq!(hand_anchor(&s, 0).map(|a| a.0), Some(LocalAnchor::ControllerLeft));
    }

    /// A 20 mm cube at (100..120, 100..120, 0..20) mm, as the evaluator draws one: a corner per
    /// triangle, its face's normal.
    fn cube() -> RenderMesh {
        let mut rm = RenderMesh::default();
        for axis in 0..3 {
            for side in [0.0f32, 1.0] {
                let n: [f32; 3] = std::array::from_fn(|k| if k == axis { side * 2.0 - 1.0 } else { 0.0 });
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let corner = |a: f32, b: f32| {
                    let mut p = [0.0f32; 3];
                    p[axis] = side;
                    p[u] = a;
                    p[v] = b;
                    [100.0 + p[0] * 20.0, 100.0 + p[1] * 20.0, p[2] * 20.0]
                };
                for (a, b) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                    rm.indices.push(rm.positions.len() as u32);
                    rm.positions.push(corner(a, b));
                    rm.normals.push(n);
                }
            }
        }
        rm
    }

    #[test]
    fn a_part_mesh_goes_as_a_welded_yup_payload_hashed_by_content() {
        let mut rm = cube();
        rm.normals[0] = [0.0; 3];
        let red = [0.8, 0.1, 0.1, 1.0];
        let m = payload(&rm, [110.0, 110.0, 10.0], red);
        assert_eq!(m.indices.len(), 36);
        assert_eq!(m.positions.len(), 25, "four corners per face shared, one corner with no normal apart");
        assert!(m.normals.iter().all(|n| close(n[0] * n[0] + n[1] * n[1] + n[2] * n[2], 1.0)));
        assert!(m.positions.iter().flatten().all(|v| close(v.abs(), 0.01)), "about the centre, in metres");
        // printer +Z (up) is the drawn frame's +Y, printer +Y is its -Z
        let top = (0..rm.normals.len()).find(|&k| rm.normals[k] == [0.0, 0.0, 1.0]).unwrap();
        let at = m.indices[top] as usize;
        assert_eq!((m.positions[at][1], m.normals[at]), (0.01, [0.0, 1.0, 0.0]));
        assert!(m.normals.contains(&[0.0, 0.0, -1.0]), "the printer's +Y face looks down -Z");
        assert_eq!(m.materials[0].albedo_rgba, red);
        let bytes = m.encode().expect("a valid local mesh");
        assert_eq!(LocalMeshPayload::decode(&bytes).unwrap().indices, m.indices);

        let local = Arc::new(PartMesh { positions: vec![[0.0; 3], [20.0, 0.0, 0.0], [0.0, 20.0, 10.0]], triangles: vec![[0, 1, 2]] });
        let mut ids = MeshIds::default();
        let (id, center) = ids.of(&local, red);
        assert_eq!(center, [10.0, 10.0, 5.0]);
        assert_eq!(ids.of(&local, red), (id, center), "hashed once per mesh");
        assert_eq!(ids.of(&Arc::new((*local).clone()), red).0, id, "the same content, the same copy");
        assert_ne!(ids.of(&local, [0.1, 0.8, 0.1, 1.0]).0, id, "another colour is another copy");
        let mut moved = (*local).clone();
        moved.positions[2][2] += 1.0;
        assert_ne!(ids.of(&Arc::new(moved), red).0, id, "a reshaped part is a new copy");
        assert_ne!(instance_id("box"), instance_id("box 2"));
    }

    #[test]
    fn the_rigs_light_is_a_finite_positive_probe_that_matches_its_hemisphere() {
        let light = TileLight { sky: [0.4, 0.42, 0.45], ground: [0.2, 0.18, 0.15], ..TileLight::default() };
        for light in [light, TileLight { display: true, ..TileLight::default() }] {
            let probe = light_probe(&light);
            assert!(probe.sh_l2.iter().flatten().chain(&probe.sun_dir).chain(&probe.sun_color).chain(&probe.ambient_floor).all(|v| v.is_finite()));
            let sun = vec3f(probe.sun_dir[0], probe.sun_dir[1], probe.sun_dir[2]);
            assert!(close(sun.length(), 1.0) && sun.y > 0.0, "the sun from above");
            assert!(probe.sh_l2[4..].iter().flatten().all(|v| *v == 0.0));
            assert!(probe.exposure > 0.0 && probe.ambient_floor.iter().all(|v| *v > 0.0));
            for k in 0..200 {
                // directions over the sphere (a Fibonacci spiral)
                let y = 1.0 - (k as f32 + 0.5) / 100.0;
                let r = (1.0 - y * y).max(0.0).sqrt();
                let a = k as f32 * 2.399_963;
                let n = vec3f(r * a.cos(), y, r * a.sin());
                let basis = [0.282_094_8, 0.488_602_5 * n.y, 0.488_602_5 * n.z, 0.488_602_5 * n.x];
                for c in 0..3 {
                    let fill: f32 = (0..4).map(|b| probe.sh_l2[b][c] * basis[b]).sum();
                    let rig = light.ground[c] + (light.sky[c] - light.ground[c]) * (n.y * 0.5 + 0.5);
                    assert!(fill > 0.0 && fill.is_finite() && close(fill, rig), "{n:?}: {fill} vs {rig}");
                    assert!(fill >= probe.ambient_floor[c] - 1e-5);
                }
            }
        }
    }
}
