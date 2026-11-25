//! A prepared picture revision: plain data, built on the prepare worker.
//!
//! The graph's frame nodes become **render units** in producer order. A unit
//! is one effect view on the drawing thread: an `FxSource` is a unit, an
//! enabled `FxEffect` or a `FrameEffect` reads one picture, and a `LayerMix` is one
//! blend unit per layer entry, each reading what is under it and the layer
//! on top (so the mixer takes any number of layers up to its bound, in
//! entry order, with no pair of decks anywhere). A `FrameLayer` and a
//! `FrameOutput` draw nothing: they resolve to the picture they were given,
//! and a layer's blend and opacity travel with that picture through every
//! such alias until a mixer reads them. An empty `FxEffect` also aliases its
//! plain input, without allocating a render unit.
//!
//! Everything that can be decided from the graph and the bundled sources is
//! decided here, where refusing leaves nothing half-made: an unknown or
//! unsupported effect, a source that is wired but does not resolve, a layer
//! style nothing can honour, mixers that disagree on the picture size, more
//! units than a graph may hold.
//!
//! A unit's `key` says what it is made of. Two generations that hold a unit
//! with the same key at the same size share the installed unit: switching
//! one source does not rebuild the others, and the shared unit is charged
//! once.

use crate::nodes::{BLEND_MODES, EFFECT_KINDS, FRAME, MAX_LAYERS};
use crate::source::ControlSnapshot;
use makepad_flow::live::plan::{qualified, EndpointKind, LiveInput, LiveNode, OwnerSlice, PlanError};
use makepad_flow::Literal;
use makepad_stage_vj_fx::effects::{admit, seed};

/// Frames of render target the datamosh engine allocates at the picture's
/// size: two RGBA32F references, two RGBA16F motion frames, the key and the
/// supplied field, the output, and its quarter-size search pyramid.
const DATAMOSH_FRAMES: f32 = 18.0;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Render units one plan may hold: a sanity bound per plan, above two full
/// layer stacks (a content layer with its own effect is three units, so two
/// stacks of eight are 48, before the fixed tail). The admission that
/// matters is `FrameLimits` (`runtime.rs`): render units and render-target
/// bytes counted across every session, units still retiring included, which
/// the host sets for its own pages.
pub const MAX_PLAN_UNITS: usize = 64;
/// Physical pixels, whatever the display's scale.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 720);

/// Effective controls and their remembered manual values. The host writes
/// both for an unwired control; a route changes only the effective slot.
/// Preparation initializes both from the authored values before migration.
pub struct ControlBank {
    targets: Box<[AtomicU32]>,
    manual: Box<[AtomicU32]>,
}

impl ControlBank {
    fn new(values: &[f32]) -> Self {
        Self {
            targets: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
            manual: values.iter().map(|value| AtomicU32::new(value.to_bits())).collect(),
        }
    }

    pub fn get(&self, index: u16) -> f32 {
        f32::from_bits(self.targets[index as usize].load(Ordering::Relaxed))
    }

    pub fn manual(&self, index: u16) -> f32 {
        f32::from_bits(self.manual[index as usize].load(Ordering::Relaxed))
    }

    pub fn set_manual(&self, index: u16, value: f32) {
        self.manual[index as usize].store(value.to_bits(), Ordering::Relaxed);
        self.set_effective(index, value);
    }

    pub fn set_effective(&self, index: u16, value: f32) {
        self.targets[index as usize].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// One control endpoint of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlSpec {
    pub index: u16,
    pub authored: f64,
    pub min: f32,
    pub max: f32,
    /// What the control *means*. A value written to one generation reaches
    /// another only when this is equal: the same node type and parameter,
    /// and for an effect's dials the same effect, since `p1` of one preset
    /// is not `p1` of another. Effective values and writes also require an
    /// identical `driver`; remembered manual values do not.
    pub signature: String,
    /// A toggle: written as 0 or 1.
    pub toggle: bool,
    /// `node.port` of the wire that drives it: writes are refused and the
    /// bank slot holds the effective, driven value.
    pub driver: Option<String>,
}

/// A same-owner wire into a control: each renderer tick, before any control
/// is read, stat `stat` of node `node` becomes the effective value of bank
/// slot `slot`. A missing or non-finite stat holds what the slot had.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameRoute {
    pub slot: u16,
    pub node: String,
    pub stat: Stat,
    pub kind: EndpointKind,
}

impl FrameRoute {
    pub fn apply(&self, value: f64, bank: &ControlBank) {
        if let Some(value) = makepad_flow::live::plan::normalize_signal(&self.kind, value) {
            bank.set_effective(self.slot, value as f32);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    Normal,
    Add,
    Screen,
    Multiply,
    /// The layer keyed against its ground colour (`user.xyz`): the ground
    /// becomes see-through, the rest lies over what is under it.
    Alpha,
    /// What is under the layer shows only where the layer differs from its
    /// ground colour; the layer itself is not drawn.
    Mask,
}

/// The layer style a frame port carries: its opacity control, its mode and
/// its key colour controls (red, green, blue).
#[derive(Clone, Copy, Debug, PartialEq)]
struct LayerStyle {
    opacity: u16,
    mode: BlendMode,
    key: [u16; 3],
}

/// What a frame port resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexRef {
    /// A declared input nothing is wired to: opaque black.
    Black,
    Unit(u16),
}

#[derive(Clone, Debug, PartialEq)]
pub enum UnitKind {
    /// A bundled effect preset.
    Fx { effect: String },
    /// One stage over `inputs[0]`.
    Effect { kind: String },
    /// `inputs[1]` over `inputs[0]`.
    Blend { mode: BlendMode },
    /// A file the application loads: a texture the decode worker fills,
    /// drawn by nothing here.
    Video,
    /// The datamosh engine (`makepad-datamosh`) between a transition's two
    /// pictures: a Rust unit, no document (see `mosh.rs`).
    Datamosh,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UnitControls {
    Fx { dials: [u16; 4], speed: u16, bpm: u16, beat: u16 },
    /// A bundled transition: its inputs retain the original A/B, and the
    /// preceding dissolve supplies the premix and the disabled output.
    Transition { dials: [u16; 3], speed: u16, bpm: u16, mix: u16, enabled: u16, premix: TexRef },
    Effect { amount: u16 },
    /// The opacity control of the layer on top (`None` is fully opaque) and
    /// its key colour controls (`None`: an unstyled picture, key black).
    Blend { opacity: Option<u16>, key: Option<[u16; 3]> },
    Video { play: u16, speed: u16, loop_in: u16, loop_out: u16, loop_enabled: u16, reverse: u16, bounce: u16, loop_beats: u16, cue_at: u16 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnitSpec {
    /// What the unit is made of: equal keys at equal sizes share a unit.
    pub key: String,
    /// The graph node the unit belongs to, qualified.
    pub node: String,
    pub kind: UnitKind,
    pub inputs: [TexRef; 2],
    pub controls: UnitControls,
    /// Frames of render target the unit is charged for, from its source's
    /// declared stages; the parsed document is checked against it.
    pub target_frames: f32,
    /// Bytes of GPU state the unit keeps at a fixed pixel size, whatever
    /// the plan's size is (a simulation's `sims:` passes), from its kit's
    /// declared worst case; the parsed document is checked against it.
    pub fixed_bytes: u64,
}

impl UnitSpec {
    /// What the unit's *document* is, whatever node or graph holds it: the
    /// key for facts that belong to the source alone (how much geometry it
    /// builds, that it cannot be built at all).
    pub fn content_key(&self) -> String {
        match &self.kind {
            UnitKind::Fx { effect } => format!("fx|{effect}"),
            UnitKind::Effect { kind } => format!("effect|{kind}"),
            UnitKind::Blend { mode } => format!("blend|{mode:?}"),
            UnitKind::Video => "video".to_string(),
            UnitKind::Datamosh => "datamosh".to_string(),
        }
    }

    /// Geometry bytes reserved for a unit whose build size is not known
    /// yet. A preset builds a mesh; a stage or a blend builds one quad or
    /// nothing. The reservation is what a build in flight is charged while
    /// it exists outside the ledger's sight; the real size replaces it.
    pub fn provisional_geometry_bytes(&self) -> u64 {
        match self.kind {
            UnitKind::Fx { .. } => 4 << 20,
            UnitKind::Effect { .. } | UnitKind::Blend { .. } => 64 << 10,
            UnitKind::Video | UnitKind::Datamosh => 0,
        }
    }

    /// The effect document the unit runs. A preset's own source for an
    /// `FxSource` or `FxEffect`; a small generated document for a stage or a blend, in the
    /// effect library's own format, so it is parsed, admitted and drawn by
    /// exactly the same code.
    pub fn source(&self) -> Option<String> {
        Some(match &self.kind {
            UnitKind::Video | UnitKind::Datamosh => return None,
            UnitKind::Fx { effect } => seed::preset_source(effect)?.to_string(),
            UnitKind::Effect { kind } => effect_source(kind),
            UnitKind::Blend { mode } => blend_source(*mode),
        })
    }
}

fn effect_source(kind: &str) -> String {
    let stage = match kind {
        "bloom" => "{kind: \"bloom\", threshold: 0.35, strength: \"p0*3.0\", levels: 3}".to_string(),
        "tiltshift" => "{kind: \"tiltshift\", focus: 0.55, width: \"p0\", levels: 3}".to_string(),
        warp => format!("{{kind: \"{warp}\", p1: \"p0\", p2: 0.5}}"),
    };
    format!("{{\n    name: \"{kind}\"\n    engine: \"screen\"\n    p0: 0.5\n    stages: [\n        {stage}\n    ]\n}}\n")
}

fn blend_source(mode: BlendMode) -> String {
    // `t` is the layer's opacity (the transition engine's p3).
    let body = match mode {
        BlendMode::Normal => "let c = a.mix(b, t)\n            return vec4(c.xyz, 1.0)",
        BlendMode::Add => "return vec4(a.xyz + b.xyz * t, 1.0)",
        BlendMode::Screen => "let one = vec3(1.0, 1.0, 1.0)\n            let c = one - (one - a.xyz) * (one - b.xyz * t)\n            return vec4(c, 1.0)",
        BlendMode::Multiply => "let one = vec3(1.0, 1.0, 1.0)\n            let c = a.xyz * (one - (one - b.xyz) * t)\n            return vec4(c, 1.0)",
        // `g` is the key colour (`self.user.xyz`). `up` is 1 per channel where
        // the pixel is lighter than the ground and 0 where it is darker; `room`
        // is how far that channel can move from the ground (`1 - g` or `g`), so
        // `k` is 0 on the ground and reaches 1 at the furthest the pixel can be.
        BlendMode::Alpha => "let g = self.user.xyz\n            let one = vec3(1.0, 1.0, 1.0)\n            let up = clamp((b.xyz - g) * 4096.0, vec3(0.0, 0.0, 0.0), one)\n            let room = max(g + (one - g * 2.0) * up, vec3(0.004, 0.004, 0.004))\n            let q = abs(b.xyz - g) / room\n            let k = clamp(max(q.x, max(q.y, q.z)), 0.0, 1.0)\n            let fg = clamp(b.xyz - g * (1.0 - k), vec3(0.0, 0.0, 0.0), one)\n            let c = a.xyz * (1.0 - k * t) + fg * t\n            return vec4(c, 1.0)",
        BlendMode::Mask => "let g = self.user.xyz\n            let one = vec3(1.0, 1.0, 1.0)\n            let up = clamp((b.xyz - g) * 4096.0, vec3(0.0, 0.0, 0.0), one)\n            let room = max(g + (one - g * 2.0) * up, vec3(0.004, 0.004, 0.004))\n            let q = abs(b.xyz - g) / room\n            let k = clamp(max(q.x, max(q.y, q.z)), 0.0, 1.0)\n            let c = a.xyz * (1.0 - t + k * t)\n            return vec4(c, 1.0)",
    };
    format!(
        "{{\n    name: \"layer {mode:?}\"\n    engine: \"transition\"\n    shader: draw.DrawVjFxDuo {{\n        trans: fn(uv: vec2, t: float) -> vec4 {{\n            let a = self.deck_a(uv)\n            let b = self.deck_b(uv)\n            {body}\n        }}\n    }}\n}}\n"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    Fps,
    Ms,
    /// Accepted worker playhead in source seconds, independent of frame decode latency.
    Position,
    /// Seconds the file lasts, 0 when unknown.
    Duration,
    RangeStart,
    RangeEnd,
    Direction,
    ClockStale,
}

pub struct FramePlan {
    pub generation: u64,
    /// Physical pixels. Every unit of the plan renders at this size.
    pub size: (u32, u32),
    /// Producers before consumers.
    pub units: Vec<UnitSpec>,
    /// `node.port` of every declared frame output to what it shows.
    pub outputs: HashMap<String, TexRef>,
    /// `node.param` to its control.
    pub controls: HashMap<String, ControlSpec>,
    pub stats: HashMap<String, Stat>,
    /// `node.cue` of every `FileVideo` to its unit.
    pub cues: HashMap<String, u16>,
    /// Units that are `FileVideo`s.
    pub videos: Vec<u16>,
    pub bank: Arc<ControlBank>,
    /// Wired controls, in node order.
    pub routes: Vec<FrameRoute>,
}

impl FramePlan {
    /// A video unit's accepted control tuple, read from this plan's bank.
    pub(crate) fn video_controls(&self, unit: &UnitSpec) -> Option<ControlSnapshot> {
        let UnitControls::Video { play, speed, loop_in, loop_out, loop_enabled, reverse, bounce, loop_beats, .. } = &unit.controls else { return None };
        Some(ControlSnapshot {
            play: self.bank.get(*play) >= 0.5,
            speed: self.bank.get(*speed),
            loop_in: self.bank.get(*loop_in),
            loop_out: self.bank.get(*loop_out),
            loop_enabled: self.bank.get(*loop_enabled) >= 0.5,
            reverse: self.bank.get(*reverse) >= 0.5,
            bounce: self.bank.get(*bounce) >= 0.5,
            loop_beats: self.bank.get(*loop_beats),
        })
    }

    /// Bytes of render target a unit of this plan is charged for.
    pub fn unit_bytes(&self, unit: &UnitSpec) -> u64 {
        ((self.size.0 as f64 * self.size.1 as f64 * 4.0 * unit.target_frames as f64).ceil() as u64).saturating_add(unit.fixed_bytes)
    }
}

fn number(node: &LiveNode, name: &str) -> Result<f64, PlanError> {
    match node.param(name) {
        Some(Literal::Num(value)) if value.is_finite() => Ok(*value),
        _ => Err(PlanError::at(&node.id, Some(name), "this parameter is a finite number")),
    }
}

fn flag(node: &LiveNode, name: &str) -> Result<bool, PlanError> {
    match node.param(name) {
        Some(Literal::Bool(value)) => Ok(*value),
        Some(Literal::Num(value)) if *value == 0.0 || *value == 1.0 => Ok(*value == 1.0),
        _ => Err(PlanError::at(&node.id, Some(name), "this parameter is a toggle")),
    }
}

fn text<'a>(node: &'a LiveNode, name: &str) -> Result<&'a str, PlanError> {
    match node.param(name) {
        Some(Literal::Str(value) | Literal::Id(value)) => Ok(value),
        _ => Err(PlanError::at(&node.id, Some(name), "this parameter is text")),
    }
}

/// The range a control of `type_name` takes, as its descriptor declares it,
/// and whether it is a toggle.
pub fn control_range(type_name: &str, param: &str) -> Option<(f32, f32, bool)> {
    Some(match (type_name, param) {
        ("FileVideo", "play" | "loop_enabled" | "reverse" | "bounce") => (0.0, 1.0, true),
        ("FileVideo", "loop_beats") => (0.0, 64.0, false),
        ("FileVideo", "speed") => (0.25, 4.0, false),
        ("FileVideo", "loop_in" | "loop_out" | "cue_at") => (0.0, 36000.0, false),
        ("FxSource" | "FxEffect", "p1" | "p2" | "p3" | "p4" | "beat") => (-1.0, 1.0, false),
        ("FrameTransition", "p1" | "p2" | "p3") => (-1.0, 1.0, false),
        ("FrameTransition", "enabled") => (0.0, 1.0, true),
        ("FxSource" | "FxEffect" | "FrameTransition", "speed") => (0.0, 4.0, false),
        ("FxSource" | "FxEffect" | "FrameTransition", "bpm") => (40.0, 240.0, false),
        ("FrameEffect", "amount") | ("FrameLayer", "opacity") | ("FrameTransition", "mix") => (0.0, 1.0, false),
        ("FrameLayer", "key_r" | "key_g" | "key_b") => (0.0, 1.0, false),
        _ => return None,
    })
}

/// A mixer's size, validated: whole numbers inside the descriptor's range.
fn mixer_size(mixer: &LiveNode) -> Result<(u32, u32), PlanError> {
    let (width, height) = (number(mixer, "width")?, number(mixer, "height")?);
    // UHD 4K either way round: each side 64..=3840, the shorter at most 2160.
    let long = makepad_stage_asset_stream::MAX_VIDEO_LONG_SIDE as f64;
    let short = makepad_stage_asset_stream::MAX_VIDEO_SHORT_SIDE as f64;
    if !(64.0..=long).contains(&width) || width.fract() != 0.0 {
        return Err(PlanError::at(&mixer.id, Some("width"), "the width is a whole number of pixels from 64 to 3840"));
    }
    if !(64.0..=long).contains(&height) || height.fract() != 0.0 {
        return Err(PlanError::at(&mixer.id, Some("height"), "the height is a whole number of pixels from 64 to 3840"));
    }
    if width.min(height) > short {
        return Err(PlanError::at(&mixer.id, Some("height"), "the shorter side is at most 2160 pixels (3840 x 2160 or 2160 x 3840 at most)"));
    }
    Ok((width as u32, height as u32))
}

pub fn compile(slice: &OwnerSlice, generation: u64) -> Result<FramePlan, PlanError> {
    // One picture size per graph in this slice. Every mixer and transition
    // is validated and all of them must agree: which one happens to come
    // first in the order never decides anything.
    let mut size: Option<((u32, u32), &str)> = None;
    for mixer in slice.nodes.iter().filter(|node| node.type_name == "LayerMix" || node.type_name == "FrameTransition") {
        let own = mixer_size(mixer)?;
        match size {
            None => size = Some((own, mixer.id.as_str())),
            Some((agreed, first)) if agreed != own => {
                return Err(PlanError::at(&mixer.id, Some("width"), format!(
                    "this mixer is {}x{} but `{first}` is {}x{}; every mixer of one picture graph has the same size for now",
                    own.0, own.1, agreed.0, agreed.1
                )));
            }
            Some(_) => {}
        }
    }
    let size = size.map_or(DEFAULT_SIZE, |(size, _)| size);

    let mut units: Vec<UnitSpec> = Vec::new();
    let mut bank: Vec<f32> = Vec::new();
    let mut controls: HashMap<String, ControlSpec> = HashMap::new();
    let mut outputs: HashMap<String, TexRef> = HashMap::new();
    let mut stats = HashMap::new();
    let mut cues = HashMap::new();
    let mut videos = Vec::new();
    // The layer style a frame port carries, through every alias of it.
    let mut styles: HashMap<String, LayerStyle> = HashMap::new();

    for node in &slice.nodes {
        let mut control = |name: &str, signature: String| -> Result<u16, PlanError> {
            let (min, max, toggle) = control_range(&node.type_name, name)
                .ok_or_else(|| PlanError::at(&node.id, Some(name), "this node has no such control"))?;
            let value = if toggle { flag(node, name)? as u8 as f64 } else { number(node, name)? };
            if !(min..=max).contains(&(value as f32)) {
                return Err(PlanError::at(&node.id, Some(name), format!("{value} is outside {min}..{max}")));
            }
            let index = bank.len() as u16;
            bank.push(value as f32);
            controls.insert(format!("{}.{name}", node.id), ControlSpec { index, authored: value, min, max, signature, toggle, driver: None });
            Ok(index)
        };
        let push = |units: &mut Vec<UnitSpec>, unit: UnitSpec| -> Result<TexRef, PlanError> {
            if units.len() >= MAX_PLAN_UNITS {
                return Err(PlanError::at(&unit.node, None, format!("the picture graph needs more than {MAX_PLAN_UNITS} render units")));
            }
            units.push(unit);
            Ok(TexRef::Unit(units.len() as u16 - 1))
        };
        // The port a declared one-picture input reads, or `None` when
        // nothing is wired to it. A wire that does not resolve is an error:
        // black means *unwired*, never *unresolved*.
        let wired = |port: &str, outputs: &HashMap<String, TexRef>| -> Result<Option<(String, TexRef)>, PlanError> {
            let Some(input) = node.input(port) else { return Ok(None) };
            frame_input(node, input)?;
            match input.sources.as_slice() {
                [] => Ok(None),
                [source] => {
                    let from = format!("{}.{}", qualified(&source.from.node), source.from.port);
                    let resolved = *outputs.get(&from).ok_or_else(|| {
                        PlanError::at(&node.id, Some(port), format!("its source `{from}` is not a frame output of this picture graph"))
                    })?;
                    Ok(Some((from, resolved)))
                }
                _ => Err(PlanError::at(&node.id, Some(port), "a one-picture input has several sources")),
            }
        };
        let mut style: Option<LayerStyle> = None;
        let resolved = match node.type_name.as_str() {
            "FxSource" | "FxEffect" => {
                let reads_frame = node.type_name == "FxEffect";
                let input = if reads_frame { wired("frame", &outputs)? } else { None };
                if let Some((from, _)) = &input {
                    if styles.contains_key(from) {
                        return Err(PlanError::at(&node.id, Some("frame"), format!(
                            "`{from}` carries a FrameLayer's blend and opacity, which only a LayerMix can honour; put the effect before the layer"
                        )));
                    }
                }
                let effect = text(node, "effect")?.to_string();
                let dial = |name: &str| format!("{}.{name}|{effect}", node.type_name);
                let dials = [control("p1", dial("p1"))?, control("p2", dial("p2"))?, control("p3", dial("p3"))?, control("p4", dial("p4"))?];
                let (speed, bpm) = (control("speed", format!("{}.speed", node.type_name))?, control("bpm", format!("{}.bpm", node.type_name))?);
                let beat = control("beat", format!("{}.beat", node.type_name))?;
                let input = input.map_or(TexRef::Black, |(_, resolved)| resolved);
                if effect.is_empty() {
                    // Keep the declared controls typed and writable, but an
                    // empty preset allocates no unit, geometry or render
                    // target: an effect passes its picture through, a source
                    // draws nothing (black, like an unwired input).
                    input
                } else {
                    // A retired preset plays its replacement (seed.rs).
                    let Some(source) = seed::preset_source(&effect) else {
                        return Err(PlanError::at(&node.id, Some("effect"), format!("`{effect}` is not a bundled or livecoded effect")));
                    };
                    let source: &str = &source;
                    // Everything the text says the live path can never run is
                    // refused here, before anything is committed: the same rules
                    // the parsed document meets again when it is installed.
                    let facts = admit::scan(source);
                    if let Some(reason) = facts.refusal() {
                        return Err(PlanError::at(&node.id, Some("effect"), format!("`{effect}` cannot run live: {reason}")));
                    }
                    let family = if reads_frame { "fx-effect" } else { "fx" };
                    push(&mut units, UnitSpec {
                        // A livecoded document's reload count is part of the
                        // unit: a saved file builds it afresh.
                        key: format!("{}|{family}|{effect}|{}", node.id, number(node, "reload").unwrap_or(0.0)),
                        node: node.id.clone(),
                        kind: UnitKind::Fx { effect },
                        inputs: [input, TexRef::Black],
                        controls: UnitControls::Fx { dials, speed, bpm, beat },
                        target_frames: facts.target_frames(size),
                        fixed_bytes: facts.fixed_bytes(),
                    })?
                }
            }
            "FrameEffect" => {
                let kind = text(node, "effect")?.to_string();
                if !EFFECT_KINDS.contains(&kind.as_str()) {
                    return Err(PlanError::at(&node.id, Some("effect"), format!("`{kind}` is not one of {}", EFFECT_KINDS.join(", "))));
                }
                let input = wired("frame", &outputs)?;
                if let Some((from, _)) = &input {
                    if styles.contains_key(from) {
                        return Err(PlanError::at(&node.id, Some("frame"), format!(
                            "`{from}` carries a FrameLayer's blend and opacity, which only a LayerMix can honour; put the effect before the layer"
                        )));
                    }
                }
                let amount = control("amount", format!("FrameEffect.amount|{kind}"))?;
                let target_frames = admit::scan(&effect_source(&kind)).target_frames(size);
                push(&mut units, UnitSpec {
                    key: format!("{}|effect|{kind}", node.id),
                    node: node.id.clone(),
                    kind: UnitKind::Effect { kind },
                    inputs: [input.map_or(TexRef::Black, |(_, resolved)| resolved), TexRef::Black],
                    controls: UnitControls::Effect { amount },
                    target_frames,
                    fixed_bytes: 0,
                })?
            }
            "FrameLayer" => {
                let name = text(node, "blend")?;
                let mode = match BLEND_MODES.iter().position(|mode| *mode == name) {
                    Some(0) => BlendMode::Normal,
                    Some(1) => BlendMode::Add,
                    Some(2) => BlendMode::Screen,
                    Some(3) => BlendMode::Multiply,
                    Some(4) => BlendMode::Alpha,
                    Some(5) => BlendMode::Mask,
                    _ => return Err(PlanError::at(&node.id, Some("blend"), format!("`{name}` is not one of {}", BLEND_MODES.join(", ")))),
                };
                let input = wired("frame", &outputs)?;
                if let Some((from, _)) = &input {
                    if styles.contains_key(from) {
                        return Err(PlanError::at(&node.id, Some("frame"), format!(
                            "`{from}` already carries a FrameLayer's blend and opacity; one picture takes one layer style"
                        )));
                    }
                }
                let opacity = control("opacity", "FrameLayer.opacity".into())?;
                let key = [
                    control("key_r", "FrameLayer.key".into())?,
                    control("key_g", "FrameLayer.key".into())?,
                    control("key_b", "FrameLayer.key".into())?,
                ];
                style = Some(LayerStyle { opacity, mode, key });
                input.map_or(TexRef::Black, |(_, resolved)| resolved)
            }
            "LayerMix" => {
                let mut under = TexRef::Black;
                if let Some(input) = node.input("layers") {
                    frame_input(node, input)?;
                    if input.sources.len() > MAX_LAYERS as usize {
                        return Err(PlanError::at(&node.id, Some("layers"), format!("{} layers arrive at a mixer of {MAX_LAYERS}", input.sources.len())));
                    }
                    for (index, source) in input.sources.iter().enumerate() {
                        let from = format!("{}.{}", qualified(&source.from.node), source.from.port);
                        let top = *outputs.get(&from).ok_or_else(|| {
                            PlanError::at(&node.id, Some("layers"), format!("entry {} reads `{from}`, which is not a frame output of this picture graph", index + 1))
                        })?;
                        let (opacity, mode, key) = match styles.get(&from) {
                            Some(style) => (Some(style.opacity), style.mode, Some(style.key)),
                            None => (None, BlendMode::Normal, None),
                        };
                        under = push(&mut units, UnitSpec {
                            key: format!("{}|blend|{index}|{mode:?}", node.id),
                            node: node.id.clone(),
                            kind: UnitKind::Blend { mode },
                            inputs: [under, top],
                            controls: UnitControls::Blend { opacity, key },
                            // The scene's targets plus the display transform's (a blend's
                            // document carries one, like every effect's).
                            target_frames: admit::SCENE_FRAMES + admit::TONE_FRAMES,
                            fixed_bytes: 0,
                        })?;
                    }
                }
                under
            }
            "FrameTransition" => {
                let a = wired("a", &outputs)?;
                let b = wired("b", &outputs)?;
                for (port, input) in [("a", &a), ("b", &b)] {
                    if let Some((from, _)) = input {
                        if styles.contains_key(from) {
                            return Err(PlanError::at(&node.id, Some(port), format!(
                                "`{from}` carries a FrameLayer's blend and opacity, which only a LayerMix can honour; a transition takes plain pictures"
                            )));
                        }
                    }
                }
                let mix = control("mix", "FrameTransition.mix".into())?;
                let effect = text(node, "effect")?.to_string();
                let enabled = control("enabled", "FrameTransition.enabled".into())?;
                let dial = |name: &str| format!("FrameTransition.{name}|{effect}");
                let dials = [control("p1", dial("p1"))?, control("p2", dial("p2"))?, control("p3", dial("p3"))?];
                let speed = control("speed", "FrameTransition.speed".into())?;
                let bpm = control("bpm", "FrameTransition.bpm".into())?;
                let inputs = [a.map_or(TexRef::Black, |(_, resolved)| resolved), b.map_or(TexRef::Black, |(_, resolved)| resolved)];
                // Empty effect preserves the original single blend unit.
                // A selected transition keeps it as the premix/fallback;
                // both units count against the normal aggregate budget.
                let premix = push(&mut units, UnitSpec {
                    key: format!("{}|transition|dissolve", node.id),
                    node: node.id.clone(),
                    kind: UnitKind::Blend { mode: BlendMode::Normal },
                    inputs,
                    controls: UnitControls::Blend { opacity: Some(mix), key: None },
                    // The scene's targets plus the display transform's (a blend's
                            // document carries one, like every effect's).
                            target_frames: admit::SCENE_FRAMES + admit::TONE_FRAMES,
                            fixed_bytes: 0,
                })?;
                if effect.is_empty() {
                    premix
                } else if effect == crate::mosh::DATAMOSH_TRANSITION {
                    // The datamosh engine takes both decks and the mix; its
                    // document is only the stand-in elsewhere.
                    push(&mut units, UnitSpec {
                        key: format!("{}|transition|datamosh", node.id),
                        node: node.id.clone(),
                        kind: UnitKind::Datamosh,
                        inputs,
                        controls: UnitControls::Transition { dials, speed, bpm, mix, enabled, premix },
                        target_frames: DATAMOSH_FRAMES,
                        fixed_bytes: 0,
                    })?
                } else {
                    if !seed::is_transition_preset(&effect) {
                        return Err(PlanError::at(&node.id, Some("effect"), format!("`{effect}` is not a bundled transition preset")));
                    }
                    let Some((_, source)) = seed::bundled_presets().iter().find(|(name, _)| *name == effect) else {
                        return Err(PlanError::at(&node.id, Some("effect"), format!("`{effect}` is not a bundled effect preset")));
                    };
                    let facts = admit::scan(source);
                    if let Some(reason) = facts.refusal() {
                        return Err(PlanError::at(&node.id, Some("effect"), format!("`{effect}` cannot run live: {reason}")));
                    }
                    push(&mut units, UnitSpec {
                        key: format!("{}|transition|fx|{effect}", node.id),
                        node: node.id.clone(),
                        kind: UnitKind::Fx { effect },
                        inputs,
                        controls: UnitControls::Transition { dials, speed, bpm, mix, enabled, premix },
                        target_frames: facts.target_frames(size),
                        fixed_bytes: facts.fixed_bytes(),
                    })?
                }
            }
            "FileVideo" => {
                let name = |param: &str| format!("FileVideo.{param}");
                let play = control("play", name("play"))?;
                let speed = control("speed", name("speed"))?;
                let loop_in = control("loop_in", name("loop_in"))?;
                let loop_out = control("loop_out", name("loop_out"))?;
                let loop_enabled = control("loop_enabled", name("loop_enabled"))?;
                let reverse = control("reverse", name("reverse"))?;
                let bounce = control("bounce", name("bounce"))?;
                let loop_beats = control("loop_beats", name("loop_beats"))?;
                let cue_at = control("cue_at", name("cue_at"))?;
                stats.insert(format!("{}.position", node.id), Stat::Position);
                stats.insert(format!("{}.duration", node.id), Stat::Duration);
                stats.insert(format!("{}.range_start", node.id), Stat::RangeStart);
                stats.insert(format!("{}.range_end", node.id), Stat::RangeEnd);
                stats.insert(format!("{}.direction", node.id), Stat::Direction);
                stats.insert(format!("{}.clock_stale", node.id), Stat::ClockStale);
                let unit = push(&mut units, UnitSpec {
                    key: format!("{}|video", node.id),
                    node: node.id.clone(),
                    kind: UnitKind::Video,
                    inputs: [TexRef::Black; 2],
                    controls: UnitControls::Video { play, speed, loop_in, loop_out, loop_enabled, reverse, bounce, loop_beats, cue_at },
                    target_frames: 0.0,
                    fixed_bytes: 0,
                })?;
                if let TexRef::Unit(index) = unit {
                    cues.insert(format!("{}.cue", node.id), index);
                    videos.push(index);
                }
                unit
            }
            "FrameOutput" => {
                stats.insert(format!("{}.fps", node.id), Stat::Fps);
                stats.insert(format!("{}.ms", node.id), Stat::Ms);
                let input = wired("frame", &outputs)?;
                // A transparent alias: the picture's layer style goes with it,
                // so a mixer reading this output layers it as authored.
                style = input.as_ref().and_then(|(from, _)| styles.get(from).copied());
                input.map_or(TexRef::Black, |(_, resolved)| resolved)
            }
            other => return Err(PlanError::at(&node.id, None, format!("the frame owner has no node type `{other}`"))),
        };
        for (port, ty) in &node.outputs {
            if ty.as_str() == FRAME {
                let name = format!("{}.{port}", node.id);
                if let Some(style) = style {
                    styles.insert(name.clone(), style);
                }
                outputs.insert(name, resolved);
            }
        }
    }
    // Wired controls. Topological order put every producer first, so its
    // stat is known; a wire this owner cannot follow is refused.
    let mut routes = Vec::new();
    for node in &slice.nodes {
        for input in node.inputs.iter().filter(|input| !input.sources.is_empty()) {
            let Some(kind) = &input.control else { continue };
            let name = format!("{}.{}", node.id, input.port);
            let source = &input.sources[0];
            let from = qualified(&source.from.node);
            let key = format!("{from}.{}", source.from.port);
            let control = controls.get_mut(&name)
                .ok_or_else(|| PlanError::at(&node.id, Some(&input.port), "this node does not read that control"))?;
            let stat = *stats.get(&key)
                .ok_or_else(|| PlanError::at(&node.id, Some(&input.port), format!("`{key}` publishes no frame scalar this control can follow")))?;
            let kind = match kind {
                kind @ EndpointKind::Toggle { .. } => kind.clone(),
                EndpointKind::Control { min, max, step, default } => EndpointKind::Control {
                    min: min.max(control.min as f64), max: max.min(control.max as f64), step: *step, default: *default,
                },
                _ => return Err(PlanError::at(&node.id, Some(&input.port), "this parameter takes no wire")),
            };
            control.driver = Some(key);
            routes.push(FrameRoute { slot: control.index, node: from, stat, kind });
        }
    }
    Ok(FramePlan { generation, size, units, outputs, controls, stats, cues, videos, bank: Arc::new(ControlBank::new(&bank)), routes })
}

/// A frame input carries frames and nothing else.
fn frame_input(node: &LiveNode, input: &LiveInput) -> Result<(), PlanError> {
    if input.ty.as_str() != FRAME {
        return Err(PlanError::at(&node.id, Some(&input.port), format!("this input takes `{FRAME}`, not `{}`", input.ty.as_str())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_flow::document::ident::{DNode, DPort};
    use makepad_flow::document::types::TypeKey;
    use makepad_flow::live::plan::{LiveInput, LiveNode, LiveSource, OwnerSlice};
    use makepad_flow::Literal;

    fn frame_out() -> Vec<(String, TypeKey)> {
        vec![("frame".to_string(), TypeKey::new(crate::nodes::FRAME))]
    }

    fn frame_in(port: &str, many: Option<u32>, from: &[&str]) -> LiveInput {
        LiveInput {
            port: port.into(),
            ty: TypeKey::new(crate::nodes::FRAME),
            many,
            sources: from.iter().enumerate().map(|(index, node)| LiveSource {
                from: DPort { node: DNode::root(*node), port: "frame".into() },
                conn: many.map(|_| index as u64 + 1),
                via: Vec::new(),
                lineage: Vec::new(),
            }).collect(),
            control: None,
        }
    }

    fn node(id: &str, type_name: &str, params: &[(&str, Literal)], inputs: Vec<LiveInput>) -> LiveNode {
        LiveNode {
            node: DNode::root(id),
            id: id.into(),
            type_name: type_name.into(),
            params: params.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
            inputs,
            outputs: frame_out(),
        }
    }

    fn source(id: &str) -> LiveNode {
        let n = |v: f64| Literal::Num(v);
        node(id, "FxSource", &[("effect", Literal::Str("09_synthwave".into())), ("reload", n(0.0)), ("p1", n(-1.0)), ("p2", n(-1.0)), ("p3", n(-1.0)), ("p4", n(-1.0)), ("speed", n(1.0)), ("bpm", n(120.0)), ("beat", n(-1.0))], Vec::new())
    }

    fn layer(id: &str, from: &str, blend: &str) -> LiveNode {
        let n = |v: f64| Literal::Num(v);
        node(id, "FrameLayer", &[("blend", Literal::Str(blend.into())), ("opacity", n(1.0)), ("key_r", n(0.0)), ("key_g", n(0.0)), ("key_b", n(0.0))], vec![frame_in("frame", None, &[from])])
    }

    fn mix(id: &str, from: &[&str]) -> LiveNode {
        node(id, "LayerMix", &[("width", Literal::Num(640.0)), ("height", Literal::Num(360.0))], vec![frame_in("layers", Some(crate::nodes::MAX_LAYERS), from)])
    }

    #[test]
    fn an_alpha_layer_keys_its_ground_inside_the_blend_unit() {
        let text = blend_source(BlendMode::Alpha);
        assert!(text.contains("self.user.xyz"), "the key colour arrives in user.xyz: {text}");
        assert!(text.contains("return vec4(c, 1.0)"), "the picture stays opaque: {text}");
        let mask = blend_source(BlendMode::Mask);
        assert!(mask.contains("self.user.xyz") && mask.contains("a.xyz *"), "a mask scales what is under it: {mask}");
    }

    #[test]
    fn a_layers_key_colour_reaches_its_blend_unit_as_three_controls() {
        let slice = OwnerSlice { owner: crate::nodes::OWNER.into(), nodes: vec![source("bg"), source("words"), layer("bg_lay", "bg", "normal"), layer("words_lay", "words", "alpha"), mix("side", &["bg_lay", "words_lay"])] };
        let plan = compile(&slice, 1).expect("the stack compiles");
        let blends: Vec<&UnitSpec> = plan.units.iter().filter(|unit| matches!(unit.kind, UnitKind::Blend { .. })).collect();
        assert_eq!(blends.len(), 2);
        assert_eq!(blends[1].kind, UnitKind::Blend { mode: BlendMode::Alpha });
        let UnitControls::Blend { opacity, key } = &blends[1].controls else { panic!("a blend unit has blend controls") };
        assert!(opacity.is_some());
        let key = key.expect("a styled layer carries its key controls");
        assert_eq!(key[0], plan.controls["words_lay.key_r"].index);
        assert_eq!(key[2], plan.controls["words_lay.key_b"].index);
    }

    #[test]
    fn an_unknown_blend_names_every_mode() {
        let slice = OwnerSlice { owner: crate::nodes::OWNER.into(), nodes: vec![source("s"), layer("l", "s", "lighten"), mix("m", &["l"])] };
        let error = compile(&slice, 1).err().expect("refused").to_string();
        assert!(error.contains("alpha") && error.contains("mask"), "{error}");
    }
}
