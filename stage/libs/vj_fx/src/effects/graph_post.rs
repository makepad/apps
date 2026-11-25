//! An effect document's post, on the shared render graph
//! (makepad-render-graph): every look is Splash, the graph runs it.
//!
//! The frame is HDR: the scene pass renders RGBA16F, display-referred (a
//! look's 0..1 colours show as authored) and keeps what is brighter than 1,
//! so an emissive over 1 glows. Then:
//!
//! * `@hdr` — the document's `post:` kits and passes that work on light
//!   (Glow, Halation, Aberration, DepthOfField, `Pass{at: @hdr ..}`);
//! * the display transform (`tone:` @shoulder by default: identity up to 1,
//!   hue-kept roll to white above; `exposure:`), a pass of this module's
//!   own Splash, written to 8-bit;
//! * `@display` — this module's display kits (Feedback trails, Blur,
//!   TiltShift, Hold and the twelve warps: Kaleido, Mirror, Chroma,
//!   Pixelate, Swirl, Ripple, Glitch, Posterize, RadialBlur, WarpTunnel,
//!   Shake, Strobe) and the graph's kits placed there (Lut, Outline), in
//!   document order;
//! * `@final` — Grain, Vignette, FramePost.
//!
//! A document without `post:` gets its kit's (a kit
//! object's `post:`, engine_kit.rs); a kit's `sims:` always run. A document writes post the way a Scene3D document does (the types come
//! from `mod.vjpost_types`, in every document's prelude):
//!
//! ```text
//! post: [Glow{strength: 0.8 threshold: 0.9}, Feedback{amount: 0.8}, Grain{amount: 0.04},
//!        Pass{at: @display reads: [@color] uniforms: {k: "pulse"} pixel: fn() -> vec4 {..}}]
//! tone: @shoulder   exposure: 1.0
//! ```
//!
//! `MotionBlur{shutter: 180 samples: @auto tol: 3}` in `post:` (or a
//! `motion_blur:` key) averages sub-frames across the shutter in locked
//! time (an export), adaptively, until the frame converges.
//!
//! Every uniform takes a number, a colour, or a binding (the document's
//! binding strings: `"0.5 + pulse"`); `{value: x mul: k}` scales one; a
//! list of 2..4 of those is one vector (`[curl, "0.2 + bass", 0, 1]`);
//! `@col_bg @col_a @col_b @col_c @seed @pointer` are the host's live palette,
//! the document's seed and the hover over the view. A kit's `sims` may be a
//! function of the document. Two uniform forms turn a signal into
//! an event for history passes: `{rise: x}` is 1 on the frame `x` crosses
//! 0.5 upward, `{steps: x scale: s}` is 1 on the frame `floor(x * s)`
//! changes (both 1 on the first frame).
//!
//! The display kits are the Splash templates in [`KIT_SOURCE`], read like
//! the render graph's: the document's object (its type holding the
//! defaults) goes in, passes come out; every pixel and helper in them is a
//! Splash function. Feedback and Hold are history passes: realtime only,
//! refused in locked time like every history (the render graph's rule).

use super::doc::Reader;
use super::expr::{Animatable, Expr, Signals};
use makepad_render_graph::plan::{Attachments, Format};
use makepad_render_graph::runner::{FrameUniforms, GraphRunner, StageInputs};
use makepad_render_graph::pass::{PassCode, PassFn};
use makepad_render_graph::{PassDecl, Stage, UniformDecl};
use makepad_widgets::makepad_script::numeric::{NumericValue, NumericValueTag};
use makepad_widgets::makepad_script::EvalLimits;
use makepad_widgets::*;

/// The render graph's kits a document's `post:` may name.
const GRAPH_KITS: &[&str] = &["glow", "halation", "aberration", "grain", "vignette", "frame_post", "lut", "dof", "outline"];

/// The display transform's curves (`tone:`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Tone {
    /// Identity up to 1, then hue-kept with a roll to white.
    #[default]
    Shoulder,
    /// Hard clip at 1 (the 8-bit frame's own behaviour).
    Clamp,
    Reinhard,
    Aces,
    Agx,
    Filmic,
}

impl Tone {
    pub fn parse(name: &str) -> Option<Tone> {
        Some(match name {
            "shoulder" => Tone::Shoulder,
            "clamp" | "none" => Tone::Clamp,
            "reinhard" => Tone::Reinhard,
            "aces" => Tone::Aces,
            "agx" => Tone::Agx,
            "filmic" => Tone::Filmic,
            _ => return None,
        })
    }

    /// The tone pass's `curve` code.
    fn code(self) -> f32 {
        match self {
            Tone::Shoulder => 0.0,
            Tone::Clamp => 1.0,
            Tone::Reinhard => 2.0,
            Tone::Aces => 3.0,
            Tone::Agx => 4.0,
            Tone::Filmic => 5.0,
        }
    }
}

/// One uniform's value per frame.
#[derive(Clone)]
pub enum PostValue {
    /// A number or a binding.
    Num(Animatable),
    /// A constant vector or colour.
    Vec([f32; 4]),
    /// 1 on the frame the value crosses 0.5 upward.
    Rise(Animatable),
    /// 1 on the frame `floor(value * scale)` changes.
    Steps(Animatable, f32),
    /// A number or binding times a constant, held within bounds
    /// (`{value: x mul: k min: lo max: hi}`; unbounded by default).
    Scaled(Animatable, f32, f32, f32),
    /// A value the host has: `@col_bg @col_a @col_b @col_c` (the live
    /// palette, the host's colour override included), `@seed` or `@pointer`.
    Host(HostValue),
    /// A list of 2..4 scalars (numbers, bindings, `@seed`) as one vector:
    /// each component its own value.
    List(Vec<PostValue>),
}

/// The values a pass uniform may take from the host (`@col_a`, `@seed`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostValue {
    /// The palette slot: 0 bg, 1 a, 2 b, 3 c.
    Color(usize),
    Seed,
    /// The hover over the view: (x, y, dx, dy) in the uv the draw reads,
    /// zeros without one ([`HostValues::pointer`]).
    Pointer,
}

/// What the host hands the graph every frame beside the signals.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostValues {
    /// bg, a, b, c.
    pub palette: [[f32; 4]; 4],
    pub seed: f32,
    /// The hover over the view: (x, y, dx, dy), zeros without one.
    pub pointer: [f32; 4],
}

/// One pass of the document's graph and its uniforms' values.
#[derive(Clone)]
pub struct PostPass {
    pub decl: PassDecl,
    pub values: Vec<PostValue>,
}

/// What a document asks of the graph.
#[derive(Clone, Default)]
pub struct PostSpec {
    pub passes: Vec<PostPass>,
    pub tone: Tone,
    pub exposure: Option<Animatable>,
    /// Entries of the document's own `post:` (for admission).
    pub entries: usize,
    /// `MotionBlur{shutter samples tol}` (in `post:`, or a `motion_blur:`
    /// key): in locked time (an export) the frame is the average of
    /// sub-frames across the shutter, as many as it takes to converge.
    pub motion_blur: Option<MotionBlur>,
    /// The pixels `linear_spec` swaps in (Splash functions of
    /// [`KIT_SOURCE`]): the tone pass keeping the range, and the decode to
    /// linear light.
    pub linear: Option<[PassFn; 2]>,
}

/// Locked-time motion blur: the shutter in degrees of a frame (180 = half
/// the frame), the most sub-frames, and the tolerance in 8-bit levels at
/// which the average counts as converged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionBlur {
    pub shutter: f32,
    pub samples: u32,
    pub tol: f32,
}

impl PostSpec {
    /// Bytes of the targets whose size is fixed in pixels, whatever the
    /// view's size is (simulation state, a lookup), as the frame plan
    /// allocates them: each target (the pass's own and its further
    /// outputs) at the pass's size, twice for a history pass.
    /// [`PostSpec::target_frames`] counts the rest.
    pub fn fixed_bytes(&self) -> u64 {
        self.passes
            .iter()
            .filter_map(|p| {
                let (w, h) = p.decl.size?;
                let texel = p.decl.format().bytes_per_texel() + p.decl.outputs.iter().map(|o| o.format.bytes_per_texel()).sum::<u64>();
                let twin = if p.decl.history { 2 } else { 1 };
                Some(twin * w.clamp(1, 16384) as u64 * h.clamp(1, 16384) as u64 * texel)
            })
            .sum()
    }

    /// Whether a pass keeps history (trails, hold): realtime only.
    pub fn has_history(&self) -> bool {
        self.passes.iter().any(|p| p.decl.history)
    }

    /// Render targets the graph needs, in frames of the view's size (the
    /// scene's own excluded; a frame is 8-bit RGBA, so an HDR target counts
    /// twice, and a history pass keeps two). Passes of a fixed pixel size
    /// are [`PostSpec::fixed_bytes`].
    pub fn target_frames(&self) -> f32 {
        self.passes
            .iter()
            .filter(|p| p.decl.size.is_none())
            .map(|p| {
                let texel = p.decl.format().bytes_per_texel() as f32 / 4.0;
                p.decl.scale * p.decl.scale * texel * if p.decl.history { 2.0 } else { 1.0 }
            })
            .sum()
    }
}

// ---------------------------------------------------------------------------
// Registration: the kits in `mod.vjpost`, and the types documents write.
// ---------------------------------------------------------------------------

/// The Splash types a document's `post:` writes (`Glow{..}` ...), each
/// tagged with its kind.
const TYPES: &[(&str, &str)] = &[
    ("Glow", "glow"),
    ("Halation", "halation"),
    ("Aberration", "aberration"),
    ("Grain", "grain"),
    ("Vignette", "vignette"),
    ("FramePost", "frame_post"),
    ("Lut", "lut"),
    ("DepthOfField", "dof"),
    ("Outline", "outline"),
    ("Pass", "pass"),
    ("MotionBlur", "motion_blur"),
    // This module's display kits (KIT_SOURCE).
    ("Feedback", "feedback"),
    ("Blur", "blur"),
    ("TiltShift", "tiltshift"),
    ("Hold", "hold"),
    ("Kaleido", "kaleido"),
    ("Mirror", "mirror"),
    ("Chroma", "chroma"),
    ("Pixelate", "pixelate"),
    ("Swirl", "swirl"),
    ("Ripple", "ripple"),
    ("Glitch", "glitch"),
    ("Posterize", "posterize"),
    ("RadialBlur", "radial_blur"),
    ("WarpTunnel", "warp_tunnel"),
    ("Shake", "shake"),
    ("Strobe", "strobe"),
];

/// Register `mod.vjpost` (once per VM): the post types, the render graph's
/// kits, this module's display kits and the display transform.
pub fn install(vm: &mut ScriptVm) {
    let modules = vm.modules();
    let have = vm.heap().value(modules, live_id!(vjpost).into(), NoTrap);
    if have.as_object().is_some() {
        return;
    }
    let m = vm.heap_mut().new_object();
    vm.heap_mut().set_value_def(modules, live_id!(vjpost).into(), m.into());
    makepad_render_graph::script::register_post_types(vm, m, TYPES);
    let errors = makepad_render_graph::script::install_kits(vm, "mod.vjpost", Some(GRAPH_KITS));
    if !errors.is_empty() {
        log!("vj post: the render graph's kits: {}", errors.join("; "));
    }
    vm.capture_errors();
    let v = vm.eval(ScriptMod::new("", "", "vjfx://post-kits", 0, 0, &KIT_SOURCE, &[]));
    let errors = vm.take_errors();
    if !errors.is_empty() || v.is_err() {
        log!("vj post: the display kits: {}", errors.join("; "));
    }
    // What documents see (`use mod.vjpost_types.*` in their prelude): the
    // types alone, with the kits' defaults, and nothing else of the module.
    let types = vm.heap_mut().new_object();
    vm.heap_mut().set_value_def(modules, live_id!(vjpost_types).into(), types.into());
    for (name, _) in TYPES {
        let t = vm.heap().value(m, LiveId::from_str(name).into(), NoTrap);
        vm.heap_mut().set_value_def(types, LiveId::from_str(name).into(), t);
    }
}

fn module(vm: &ScriptVm) -> Option<ScriptObject> {
    vm.heap().value(vm.modules(), live_id!(vjpost).into(), NoTrap).as_object()
}

fn field(vm: &ScriptVm, o: ScriptObject, name: &str) -> ScriptValue {
    let v = vm.heap().value(o, LiveId::from_str(name).into(), NoTrap);
    if v.is_err() {
        NIL
    } else {
        v
    }
}

fn list(vm: &ScriptVm, v: ScriptValue) -> Vec<ScriptValue> {
    let h = vm.heap();
    if let Some(a) = v.as_array() {
        return (0..h.array_len(a)).map(|i| h.array_index(a, i, NoTrap)).collect();
    }
    if let Some(o) = v.as_object() {
        return (0..h.vec_len(o)).map(|i| h.vec_value(o, i, NoTrap)).collect();
    }
    Vec::new()
}

// ---------------------------------------------------------------------------
// Reading a document.
// ---------------------------------------------------------------------------

/// Read `post:`, `tone:` and `exposure:`.
pub(crate) fn read(r: &mut Reader) -> PostSpec {
    install(r.vm);
    let mut spec = PostSpec::default();
    let doc = r.obj;
    if let Some(t) = r.string(live_id!(tone)) {
        match Tone::parse(t.trim_start_matches('@')) {
            Some(tone) => spec.tone = tone,
            None => r.warnings.push(format!("tone '{t}' unknown (shoulder/clamp/reinhard/aces/agx/filmic)")),
        }
    }
    if !r.value(live_id!(exposure)).is_nil() {
        spec.exposure = Some(r.anim(live_id!(exposure), 1.0));
    }
    // The graph orders by stage; within a stage, document order.
    if let Some(o) = r.value(live_id!(motion_blur)).as_object() {
        spec.motion_blur = Some(read_motion_blur(r.vm, o));
    }
    // No `post:` of its own: the document's kit's default (a kit object's
    // `post:`, engine_kit.rs), if its engine is a kit.
    let mut post = r.value(live_id!(post));
    spec.entries = list(r.vm, post).len();
    if post.is_nil() {
        if let Some(engine) = r.string(live_id!(engine)) {
            let name = super::engine_kit::find(&engine).map(|k| k.engine.clone()).unwrap_or(engine);
            if let Some(kit) = super::engine_kit::kit_object(r.vm, &name) {
                post = field(r.vm, kit, "post");
            }
        }
    }
    // Simulation state (`@pre` passes) from the kit and from the document:
    // a document's own `post:` never replaces its kit's sims.
    let mut items = list(r.vm, post);
    if let Some(engine) = r.string(live_id!(engine)) {
        let name = super::engine_kit::find(&engine).map(|k| k.engine.clone()).unwrap_or(engine);
        if let Some(kit) = super::engine_kit::kit_object(r.vm, &name) {
            let mut sims = field(r.vm, kit, "sims");
            // A kit's sims may depend on the document: a function of it.
            if sims.as_object().is_some_and(|o| r.vm.heap().is_fn(o)) {
                r.vm.capture_errors();
                let (built, _) = r.vm.eval_bounded(&EvalLimits::DOC_LOAD, |vm| vm.call(sims, &[doc.into()]));
                let errors = r.vm.take_errors();
                if !errors.is_empty() || built.is_err() {
                    r.warnings.push(format!("the {name} kit's sims did not build: {}", errors.join("; ")));
                    sims = NIL;
                } else {
                    sims = built;
                }
            }
            items.extend(list(r.vm, sims));
        }
    }
    let sims = r.value(live_id!(sims));
    items.extend(list(r.vm, sims));
    // Every entry the one way (render_graph::script::read_post_entry): a
    // `Pass{}`, a kit's passes (names prefixed `p<i>_`), or one of ours.
    let mut reads: Vec<makepad_render_graph::script::PassRead> = Vec::new();
    if let Some(m) = module(r.vm) {
        for (i, item) in items.into_iter().enumerate() {
            let label = format!("post[{i}]");
            let Some(kind) = makepad_render_graph::script::post_kind(r.vm, item) else {
                r.warnings.push(format!("{label} is not a post effect (Glow{{..}}, Grain{{..}}, Pass{{..}}, ...)"));
                continue;
            };
            match makepad_render_graph::script::read_post_entry(r.vm, m, &kind, item, &label, &format!("p{i}_")) {
                Ok(makepad_render_graph::script::PostEntry::Passes(passes)) => reads.extend(passes),
                Ok(makepad_render_graph::script::PostEntry::Host(o)) if kind == "motion_blur" => spec.motion_blur = Some(read_motion_blur(r.vm, o)),
                Ok(makepad_render_graph::script::PostEntry::Host(_)) => r.warnings.push(format!("{label}: `{kind}` is not a post effect here")),
                Err(e) => r.warnings.push(e),
            }
        }
        // The display transform, between @hdr and @display.
        let tone = field(r.vm, m, "tone");
        match makepad_render_graph::script::read_pass(r.vm, tone, "tone") {
            Ok(read) => reads.push(read),
            Err(e) => r.warnings.push(e),
        }
        let pixel = |name: &str| makepad_render_graph::script::fn_code(r.vm, field(r.vm, m, name));
        spec.linear = pixel("tone_linear_pixel").zip(pixel("linear_decode_pixel")).map(|(a, b)| [a, b]);
    }
    for read in reads {
        let mut decl = read.decl;
        let label = decl.label.clone();
        let mut values = Vec::new();
        for (name, value) in read.uniforms {
            let (width, value) = post_value(r, value, &format!("{label}.{name}"));
            decl.uniforms.push(UniformDecl { name, width });
            values.push(value);
        }
        if let Err(e) = decl.validate() {
            r.warnings.push(format!("{label}: {e}"));
            continue;
        }
        spec.passes.push(PostPass { decl, values });
    }
    // The tone pass's own uniforms come from the document's keys.
    if let Some(tone) = spec.passes.iter_mut().find(|p| p.decl.label.starts_with("tone")) {
        for (u, v) in tone.decl.uniforms.iter().zip(tone.values.iter_mut()) {
            match u.name.as_str() {
                "curve" => *v = PostValue::Num(Animatable::Const(spec.tone.code())),
                "expo" => {
                    if let Some(e) = &spec.exposure {
                        *v = PostValue::Num(e.clone());
                    }
                }
                _ => {}
            }
        }
    }
    spec
}

fn read_motion_blur(vm: &mut ScriptVm, o: ScriptObject) -> MotionBlur {
    let num = |vm: &mut ScriptVm, name: &str, default: f32| field(vm, o, name).as_number().map_or(default, |v| v as f32);
    let auto = field(vm, o, "samples").as_id().is_some_and(|id| id.to_string() == "auto");
    let samples = if auto { 324 } else { num(vm, "samples", 324.0).clamp(4.0, 324.0) as u32 };
    MotionBlur { shutter: num(vm, "shutter", 180.0).clamp(0.0, 360.0), samples, tol: num(vm, "tol", 3.0).clamp(0.25, 64.0) }
}

/// A binding written as Splash: a function (`fn(beat) { return
/// floor(beat) }`) or `{bind: fn(beat, seed) {..} seed: 7}`.
fn is_binding_fn(vm: &ScriptVm, v: ScriptValue) -> bool {
    let Some(o) = v.as_object() else { return false };
    vm.heap().is_fn(o) || field(vm, o, "bind").as_object().is_some_and(|f| vm.heap().is_fn(f))
}

fn anim_of(r: &mut Reader, v: ScriptValue, path: &str) -> Animatable {
    if is_binding_fn(r.vm, v) {
        let o = v.as_object().unwrap();
        let (f, args) = if r.vm.heap().is_fn(o) {
            (v, Vec::new())
        } else {
            let args = makepad_render_graph::script::own_fields(r.vm, o)
                .into_iter()
                .filter(|n| n != "bind")
                .filter_map(|n| field(r.vm, o, &n).as_number().map(|x| (n, x as f32)))
                .collect();
            (field(r.vm, o, "bind"), args)
        };
        let Some((_, text)) = makepad_render_graph::script::fn_text(r.vm, f) else {
            r.warnings.push(format!("{path}: a binding function is a Splash function: fn(beat) {{ return .. }}"));
            return Animatable::Const(0.0);
        };
        return match Expr::compile_fn(&text, &args) {
            Ok(e) => Animatable::Bound(e),
            Err(err) => {
                r.warnings.push(format!("{path}: bad binding — {err}"));
                Animatable::Const(0.0)
            }
        };
    }
    if v.is_string_like() {
        let src = r.vm.heap_mut().cast_to_owned_string(v, "vj post binding").unwrap_or_default();
        return match Expr::compile(&src) {
            Ok(e) => Animatable::Bound(e),
            Err(err) => {
                r.warnings.push(format!("{path}: bad binding — {err}"));
                Animatable::Const(0.0)
            }
        };
    }
    if let Some(b) = v.as_bool() {
        return Animatable::Const(if b { 1.0 } else { 0.0 });
    }
    match v.as_number() {
        Some(n) => Animatable::Const(n as f32),
        None => {
            r.warnings.push(format!("{path}: expected a number or a binding string"));
            Animatable::Const(0.0)
        }
    }
}

/// A uniform's value and width.
fn post_value(r: &mut Reader, v: ScriptValue, path: &str) -> (u8, PostValue) {
    if v.is_nil() {
        return (1, PostValue::Num(Animatable::Const(0.0)));
    }
    if let Some(id) = v.as_id() {
        let host = match id.to_string().as_str() {
            "col_bg" => Some((4, HostValue::Color(0))),
            "col_a" => Some((4, HostValue::Color(1))),
            "col_b" => Some((4, HostValue::Color(2))),
            "col_c" => Some((4, HostValue::Color(3))),
            "seed" => Some((1, HostValue::Seed)),
            "pointer" => Some((4, HostValue::Pointer)),
            _ => None,
        };
        return match host {
            Some((width, h)) => (width, PostValue::Host(h)),
            None => {
                r.warnings.push(format!("{path}: @{id} is not a host value (@col_bg @col_a @col_b @col_c @seed @pointer)"));
                (1, PostValue::Num(Animatable::Const(0.0)))
            }
        };
    }
    if is_binding_fn(r.vm, v) {
        return (1, PostValue::Num(anim_of(r, v, path)));
    }
    if let Some(o) = v.as_object() {
        let rise = field(r.vm, o, "rise");
        if !rise.is_nil() {
            return (1, PostValue::Rise(anim_of(r, rise, path)));
        }
        let value = field(r.vm, o, "value");
        if !value.is_nil() {
            let mul = field(r.vm, o, "mul").as_number().unwrap_or(1.0) as f32;
            let lo = field(r.vm, o, "min").as_number().map_or(f32::NEG_INFINITY, |v| v as f32);
            let hi = field(r.vm, o, "max").as_number().map_or(f32::INFINITY, |v| v as f32);
            return (1, PostValue::Scaled(anim_of(r, value, path), mul, lo, hi));
        }
        let steps = field(r.vm, o, "steps");
        if !steps.is_nil() {
            let scale = field(r.vm, o, "scale").as_number().unwrap_or(1.0) as f32;
            return (1, PostValue::Steps(anim_of(r, steps, path), scale));
        }
    }
    if v.is_string_like() || v.as_number().is_some() || v.as_bool().is_some() {
        return (1, PostValue::Num(anim_of(r, v, path)));
    }
    // A list of 2..4 scalars (numbers, bindings, @seed): one vector whose
    // components are their own values.
    if let Some(a) = v.as_array() {
        let items: Vec<ScriptValue> = (0..r.vm.heap().array_len(a)).map(|i| r.vm.heap().array_index(a, i, NoTrap)).collect();
        if (2..=4).contains(&items.len()) {
            let mut out = Vec::new();
            for (k, item) in items.into_iter().enumerate() {
                let (width, value) = post_value(r, item, &format!("{path}[{k}]"));
                if width != 1 {
                    r.warnings.push(format!("{path}[{k}]: a vector's parts are numbers or bindings"));
                }
                out.push(value);
            }
            return (out.len() as u8, PostValue::List(out));
        }
    }
    let numeric = NumericValue::from_script_value_heap(r.vm.heap(), v, Default::default());
    match numeric.kind() {
        NumericValueTag::Vec2 => { let a = numeric.as_vec2().unwrap(); (2, PostValue::Vec([a.x, a.y, 0.0, 0.0])) },
        NumericValueTag::Vec3 => { let a = numeric.as_vec3().unwrap(); (3, PostValue::Vec([a.x, a.y, a.z, 0.0])) },
        NumericValueTag::Vec4 => { let a = numeric.as_vec4().unwrap(); (4, PostValue::Vec([a.x, a.y, a.z, a.w])) },
        NumericValueTag::F64 => { let f = numeric.as_f64().unwrap(); (1, PostValue::Num(Animatable::Const(f as f32))) },
        _ => {
            if let Some(c) = v.as_color() {
                let c = Vec4f::from_u32(c);
                return (4, PostValue::Vec([c.x, c.y, c.z, c.w]));
            }
            r.warnings.push(format!("{path}: expected a number, a colour or a binding"));
            (1, PostValue::Num(Animatable::Const(0.0)))
        }
    }
}

// ---------------------------------------------------------------------------
// Running it.
// ---------------------------------------------------------------------------

/// The graph for one view: its runner and the event uniforms' memory.
#[derive(Default)]
pub struct PostRun {
    runner: GraphRunner,
    spec: Option<PostSpec>,
    /// The document's own spec (`spec` is it as planned: linear output
    /// rewrites it, see [`PostRun::set_linear_output`]).
    source: Option<PostSpec>,
    linear: bool,
    /// Per pass, per uniform: last frame's value of a `rise` / `steps`.
    memory: Vec<Vec<f32>>,
    frame: u64,
    first_last: Option<(DrawPassId, DrawPassId)>,
    /// A report of the last plan or compile error, once.
    reported: usize,
}

impl PostRun {
    /// A new document's graph: the last one's passes withdrawn and a fresh
    /// runner, so nothing of that document carries over (its targets keep
    /// their pixels across plans, its history twins their frames; a pass
    /// that reads its target before covering it would see them).
    pub fn load(&mut self, cx: &mut Cx, spec: &PostSpec) {
        self.reset(cx);
        self.runner = GraphRunner::default();
        self.reported = 0;
        self.configure(spec);
    }

    pub fn configure(&mut self, spec: &PostSpec) {
        self.source = Some(spec.clone());
        let spec = &if self.linear { linear_spec(spec) } else { spec.clone() };
        let decls: Vec<PassDecl> = spec.passes.iter().map(|p| p.decl.clone()).collect();
        self.runner.set_passes(&decls);
        self.memory = spec.passes.iter().map(|p| vec![f32::NAN; p.values.len()]).collect();
        self.spec = Some(spec.clone());
        self.first_last = None;
        // The passes' `frame` (grain, dither, temporal taps) counts this
        // document's frames: carried over, a document's picture would
        // depend on how many frames ran before it.
        self.frame = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.runner.is_empty()
    }

    /// Linear output for an HDR host (a Motion frame at `color: @hdr`):
    /// the display transform keeps the frame's range (no curve, nothing
    /// clamped), every pass after it writes f16, and a last pass decodes
    /// the display-referred frame to linear light. Off: the document's
    /// display transform and 8-bit output.
    pub fn set_linear_output(&mut self, on: bool) {
        if self.linear == on {
            return;
        }
        self.linear = on;
        if let Some(spec) = self.source.clone() {
            self.configure(&spec);
        }
    }

    pub fn linear_output(&self) -> bool {
        self.linear
    }

    /// The first and the last pass the last run recorded.
    pub fn last_run(&self) -> Option<(DrawPassId, DrawPassId)> {
        self.first_last
    }

    /// Passes the last run recorded.
    pub fn pass_count(&self) -> usize {
        Stage::ALL.iter().map(|s| self.runner.last_run(*s).len()).sum()
    }

    /// Start history cold and drop recorded passes (targets stay).
    pub fn reset(&mut self, cx: &mut Cx) {
        self.runner.reset_history(cx);
        for m in &mut self.memory {
            m.iter_mut().for_each(|v| *v = f32::NAN);
        }
        self.first_last = None;
    }

    /// As [`Self::reset`], and the graph's targets give their GPU storage
    /// back until the next run.
    pub fn release(&mut self, cx: &mut Cx) {
        self.reset(cx);
        self.runner.release_targets(cx);
    }

    /// Attach the last run's passes again, unchanged (no history advances).
    pub fn reattach(&self, cx: &mut Cx2d) {
        let order: Vec<Stage> = Stage::ALL.into_iter().filter(|s| !self.runner.last_run(*s).is_empty()).collect();
        for (k, stage) in order.iter().enumerate() {
            let parent = order.get(k + 1).and_then(|s| self.runner.last_run(*s).first().copied());
            self.runner.reattach(cx, *stage, parent);
        }
    }

    /// This frame's uniform values of the passes in `stages` (the others
    /// read zero; an event uniform advances only when its pass runs).
    fn values(&mut self, sig: &Signals, host: &HostValues, stages: &[Stage]) -> Vec<makepad_render_graph::PassValues> {
        let Some(spec) = &self.spec else { return Vec::new() };
        spec.passes
            .iter()
            .zip(self.memory.iter_mut())
            .map(|(p, mem)| {
                if !stages.contains(&p.decl.stage) {
                    return vec![[0.0; 4].into(); p.values.len()];
                }
                p.values
                    .iter()
                    .zip(mem.iter_mut())
                    .map(|(v, last)| eval_value(v, last, sig, host).into())
                    .collect()
            })
            .collect()
    }

    /// Run the graph over the scene's colour (`depth` when the scene has
    /// one) at `pixels`, returning the finished 8-bit frame, or `None`
    /// while the graph is not ready (compiling, or refused: then `errors`
    /// says why). The passes attach under the pass being drawn.
    fn prepare(&mut self, cx: &mut Cx2d, pixels: (u32, u32), depth: bool) -> Result<bool, String> {
        let attachments = Attachments { depth, ..Default::default() };
        let ready = self.runner.prepare(cx.cx, pixels, attachments, &[], false, 1 << 30);
        if !self.runner.errors.is_empty() && self.reported < self.runner.errors.len() {
            let e = self.runner.errors[self.reported..].join("; ");
            self.reported = self.runner.errors.len();
            return Err(e);
        }
        Ok(ready)
    }

    fn frame(&self, sig: &Signals) -> FrameUniforms {
        FrameUniforms {
            time: sig.0[Signals::TIME],
            frame: self.frame as f32,
            ss_tap: -1.0,
            seed: 0.0,
            exposure: 1.0,
            camera: [-1.0, -0.2, 0.0, 1.0],
        }
    }

    /// Bytes the graph's targets take (history pairs included); 0 before
    /// its first plan.
    pub fn plan_bytes(&self) -> u64 {
        self.runner.plan().map_or(0, |p| p.bytes())
    }

    /// Frames the graph has run (each `@pre` step, or each chain run of a
    /// graph without simulation state).
    pub fn steps(&self) -> u64 {
        self.frame
    }

    /// Whether the document has `@pre` passes (simulation state).
    pub fn has_pre(&self) -> bool {
        self.runner.has_stage(Stage::Pre)
    }

    /// Run the `@pre` passes (simulation state) before the scene: their
    /// last pass parents under `consumer`, the scene pass that reads them.
    /// `color` is only a stand-in the stage never reads. False while the
    /// graph is not ready.
    pub fn run_pre(&mut self, cx: &mut Cx2d, color: &Texture, pixels: (u32, u32), sig: &Signals, host: &HostValues, consumer: DrawPassId) -> Result<bool, String> {
        if !self.has_pre() {
            return Ok(true);
        }
        if !self.prepare(cx, pixels, true)? {
            return Ok(false);
        }
        self.frame += 1;
        let values = self.values(sig, host, &[Stage::Pre]);
        let frame = self.frame(sig);
        let inputs = StageInputs { color, depth: None, normal: None, velocity: None, glow: None, id: None, named: &[] };
        self.runner.run_stage(cx, Stage::Pre, &inputs, &values, frame, Some(consumer));
        Ok(true)
    }

    /// A named pass's output (simulation state) for the scene's draws.
    pub fn state(&self, name: &str) -> Option<Texture> {
        self.runner.output(name)
    }

    pub fn run(&mut self, cx: &mut Cx2d, color: &Texture, depth: Option<&Texture>, pixels: (u32, u32), sig: &Signals, host: &HostValues) -> Result<Option<Texture>, String> {
        if self.runner.is_empty() {
            return Ok(Some(color.clone()));
        }
        if !self.prepare(cx, pixels, depth.is_some())? {
            return Ok(None);
        }
        let stages = [Stage::Hdr, Stage::Display, Stage::Final];
        let values = self.values(sig, host, &stages);
        if !self.has_pre() {
            self.frame += 1;
        }
        let frame = self.frame(sig);
        // Each stage's last pass parents under the next stage's first, so
        // the whole chain runs in order whatever the pass-pool ids say.
        let order: Vec<Stage> = stages.into_iter().filter(|s| self.runner.has_stage(*s)).collect();
        let mut current = color.clone();
        let mut first = None;
        let mut last = None;
        for (k, stage) in order.iter().enumerate() {
            let parent = order.get(k + 1).and_then(|s| self.runner.pass_ids(*s).first().copied());
            let inputs = StageInputs { color: &current, depth, normal: None, velocity: None, glow: None, id: None, named: &[] };
            if let Some((out, head)) = self.runner.run_stage(cx, *stage, &inputs, &values, frame, parent) {
                first.get_or_insert(head);
                last = self.runner.last_run(*stage).last().copied();
                current = out;
            }
        }
        self.first_last = first.zip(last);
        Ok(Some(current))
    }
}

/// `spec` for linear output: the tone pass passes the frame through at
/// its exposure (display-referred, over 1 kept), the passes after it write
/// f16, and a last pass decodes to linear light.
fn linear_spec(spec: &PostSpec) -> PostSpec {
    let mut out = spec.clone();
    let Some([tone, decode_px]) = spec.linear.clone() else { return out };
    let mut decode = None;
    for p in &mut out.passes {
        if p.decl.label.starts_with("tone") {
            p.decl.format = Some(Format::Rgba16f);
            p.decl.pixel = PassCode::Fn(tone.clone());
            let mut d = p.clone();
            d.decl.label = "linear_output".to_string();
            d.decl.stage = Stage::Final;
            d.decl.history = false;
            d.decl.pixel = PassCode::Fn(decode_px.clone());
            decode = Some(d);
        } else if matches!(p.decl.stage, Stage::Display | Stage::Final) && p.decl.format() == Format::Rgba8 {
            p.decl.format = Some(Format::Rgba16f);
        }
    }
    out.passes.extend(decode);
    out
}

/// One uniform's value this frame (`last`: an event's memory).
fn eval_value(v: &PostValue, last: &mut f32, sig: &Signals, host: &HostValues) -> [f32; 4] {
    match v {
        PostValue::Num(a) => [a.value(sig), 0.0, 0.0, 0.0],
        PostValue::Scaled(a, k, lo, hi) => [(a.value(sig) * k).max(*lo).min(*hi), 0.0, 0.0, 0.0],
        PostValue::Host(HostValue::Color(i)) => host.palette[*i],
        PostValue::Host(HostValue::Seed) => [host.seed, 0.0, 0.0, 0.0],
        PostValue::Host(HostValue::Pointer) => host.pointer,
        PostValue::Vec(c) => *c,
        PostValue::List(items) => {
            let mut out = [0.0; 4];
            for (k, item) in items.iter().take(4).enumerate() {
                let mut unused = f32::NAN;
                out[k] = eval_value(item, &mut unused, sig, host)[0];
            }
            out
        }
        PostValue::Rise(a) => {
            let now = a.value(sig);
            let fire = now >= 0.5 && !(*last >= 0.5);
            *last = now;
            [if fire { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]
        }
        PostValue::Steps(a, scale) => {
            let now = (a.value(sig) * scale).floor();
            let fire = now != *last;
            *last = now;
            [if fire { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]
        }
    }
}

/// The display kits and the display transform, in Splash (module
/// `mod.vjpost`; the render graph's kits sit beside them).
pub const KIT_SOURCE: &str = r##"
use mod.std.*
use mod.math.*
use mod.pod.*

// Each display kit's defaults, on its type (a document's `Feedback{..}`
// derives from it).
mod.vjpost.Feedback = mod.vjpost.Feedback{amount: 0.85 zoom: 1.01 rotate: 0.0 dim: 0.97}
mod.vjpost.Blur = mod.vjpost.Blur{levels: 2}
mod.vjpost.TiltShift = mod.vjpost.TiltShift{focus: 0.55 width: 0.25 levels: 3}
mod.vjpost.Hold = mod.vjpost.Hold{trigger: 0.0 beats: 4.0 mix: 1.0 bands: 1.0 stagger: 0.0 axis: "h"}
mod.vjpost.Kaleido = mod.vjpost.Kaleido{p1: 0.5 p2: 0.5}
mod.vjpost.Mirror = mod.vjpost.Mirror{p1: 0.5 p2: 0.5}
mod.vjpost.Chroma = mod.vjpost.Chroma{p1: 0.5 p2: 0.5}
mod.vjpost.Pixelate = mod.vjpost.Pixelate{p1: 0.5 p2: 0.5}
mod.vjpost.Swirl = mod.vjpost.Swirl{p1: 0.5 p2: 0.5}
mod.vjpost.Ripple = mod.vjpost.Ripple{p1: 0.5 p2: 0.5}
mod.vjpost.Glitch = mod.vjpost.Glitch{p1: 0.5 p2: 0.5}
mod.vjpost.Posterize = mod.vjpost.Posterize{p1: 0.5 p2: 0.5}
mod.vjpost.RadialBlur = mod.vjpost.RadialBlur{p1: 0.5 p2: 0.5}
mod.vjpost.WarpTunnel = mod.vjpost.WarpTunnel{p1: 0.5 p2: 0.5}
mod.vjpost.Shake = mod.vjpost.Shake{p1: 0.5 p2: 0.5}
mod.vjpost.Strobe = mod.vjpost.Strobe{p1: 0.5 p2: 0.5}

// ---------------------------------------------------------------- display transform
// Between @hdr and @display: exposure, then the curve, written 8-bit. The
// scene is display-referred (a look's 0..1 colours are what it wants on
// screen), so the shoulder and the clip work on it directly; the film
// curves take it to linear light and back.
mod.vjpost.tone = {at: @hdr format: @rgba8 reads: [@color] uniforms: {curve: 0.0 expo: 1.0}
    // The curves are the render graph's (ToneCurves: one of each).
    helpers: mod.draw.ToneCurves{
        film: fn(c: vec3) -> vec3 {
            let lin = self.from_srgb(c)
            if self.curve < 2.5 {
                return self.to_srgb(lin / (lin + vec3(1.0, 1.0, 1.0)))
            }
            if self.curve < 3.5 {
                return self.to_srgb(self.aces(lin * 0.6))
            }
            if self.curve < 4.5 {
                return self.to_srgb(self.agx(lin))
            }
            let w = self.filmic(vec3(11.2, 11.2, 11.2))
            return self.to_srgb(clamp(self.filmic(lin * 2.0) / w, vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0)))
        }
    }
    pixel: fn() -> vec4 {
        let c = self.color.sample(self.uv()).xyz * self.expo
        if self.curve < 0.5 {
            return vec4(self.shoulder(c), 1.0)
        }
        if self.curve < 1.5 {
            return vec4(clamp(c, vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0)), 1.0)
        }
        return vec4(self.film(c), 1.0)
    }}

// Linear output (an HDR host, `linear_spec`): the tone pass keeps the
// frame's range at its exposure, and a last pass decodes the
// display-referred frame to linear light.
mod.vjpost.tone_linear_pixel = fn() -> vec4 {
    return vec4(max(self.color.sample(self.uv()).xyz * self.expo, vec3(0.0, 0.0, 0.0)), 1.0)
}
mod.vjpost.linear_decode_pixel = fn() -> vec4 {
    let c = self.color.sample(self.uv())
    return vec4(self.from_srgb(c.xyz), c.w)
}

// ---------------------------------------------------------------- feedback
// Trails: last frame's output re-projected (zoom, rotate) and screen-blended
// under the fresh frame. `amount` the trail, `dim` its decay per frame.
mod.vjpost.kit_feedback = fn(p) {
    return [{at: @display history: true reads: [@color, @history] slots: ["scene", "prev"]
        uniforms: {amount: p.amount zoom: p.zoom turn: p.rotate dim: p.dim}
        pixel: fn() -> vec4 {
            let uv = self.uv()
            let c = uv - vec2(0.5, 0.5)
            let cs = cos(self.turn)
            let sn = sin(self.turn)
            let rot = vec2(c.x * cs - c.y * sn, c.x * sn + c.y * cs)
            let puv = rot / self.zoom + vec2(0.5, 0.5)
            let scene = self.scene.sample(uv)
            let inside = step(0.0, puv.x) * step(puv.x, 1.0) * step(0.0, puv.y) * step(puv.y, 1.0)
            let prev = self.prev.sample(clamp(puv, vec2(0.0, 0.0), vec2(1.0, 1.0))) * inside
            let trail = prev.xyz * clamp(self.amount, 0.0, 1.0) * clamp(self.dim, 0.0, 1.0) * self.history_ready()
            let rgb = vec3(1.0, 1.0, 1.0) - (vec3(1.0, 1.0, 1.0) - scene.xyz) * (vec3(1.0, 1.0, 1.0) - trail)
            return vec4(rgb, 1.0)
        }}]
}

// ---------------------------------------------------------------- blur pyramid
// Downs: a 13-tap (soft-gated below luma 0.35) at 1/2, 1/4, ...; ups: a tent
// one doubling at a time back to full size (never a stretch of a deep mip).
mod.vjpost.down_helpers = {
    tap: fn(uv: vec2) -> vec4 {
        let c = self.src.sample(clamp(uv, vec2(0.0, 0.0), vec2(1.0, 1.0)))
        let lum = dot(c.xyz, vec3(0.299, 0.587, 0.114))
        let gate = smoothstep(0.0, 0.3501, lum)
        return vec4(c.xyz * gate, c.w)
    }
}
mod.vjpost.down_pixel = fn() -> vec4 {
    let size = self.src.size()
    let texel = vec2(1.0 / max(size.x, 1.0), 1.0 / max(size.y, 1.0))
    let uv = self.uv()
    return self.tap(uv) * 0.25
        + (self.tap(uv + texel * vec2(-1.0, 1.0)) + self.tap(uv + texel * vec2(1.0, 1.0)) + self.tap(uv + texel * vec2(-1.0, -1.0)) + self.tap(uv + texel * vec2(1.0, -1.0))) * 0.125
        + (self.tap(uv + texel * vec2(0.0, 1.5)) + self.tap(uv + texel * vec2(-1.5, 0.0)) + self.tap(uv + texel * vec2(1.5, 0.0)) + self.tap(uv + texel * vec2(0.0, -1.5))) * 0.0625
}
mod.vjpost.up_helpers = {
    tap: fn(uv: vec2) -> vec4 {
        return self.src.sample(clamp(uv, vec2(0.0, 0.0), vec2(1.0, 1.0)))
    }
}
mod.vjpost.up_pixel = fn() -> vec4 {
    let size = self.src.size()
    let texel = vec2(0.5 / max(size.x, 1.0), 0.5 / max(size.y, 1.0))
    let uv = self.uv()
    return self.tap(uv) * 0.25
        + (self.tap(uv + texel * vec2(1.0, 0.0)) + self.tap(uv + texel * vec2(-1.0, 0.0)) + self.tap(uv + texel * vec2(0.0, 1.0)) + self.tap(uv + texel * vec2(0.0, -1.0))) * 0.125
        + (self.tap(uv + texel * vec2(1.0, 1.0)) + self.tap(uv + texel * vec2(-1.0, 1.0)) + self.tap(uv + texel * vec2(1.0, -1.0)) + self.tap(uv + texel * vec2(-1.0, -1.0))) * 0.0625
}
// `n` levels (1..4); the last up writes the frame when `last_named` is
// false, else it is "u<n-1>".
mod.vjpost.pyramid = fn(n, last_named) {
    let dn = ["d0", "d1", "d2", "d3"]
    let un = ["u0", "u1", "u2", "u3"]
    let sc = [0.5, 0.25, 0.125, 0.0625]
    let out = []
    var src = @color
    for l in 0..n {
        out.push({at: @display name: dn[l] reads: [src] slots: ["src"] scale: sc[l] helpers: mod.vjpost.down_helpers pixel: mod.vjpost.down_pixel})
        src = dn[l]
    }
    for k in 0..n {
        let back = n - 1 - k
        var s = 1.0
        if back > 0 {
            s = sc[back - 1]
        }
        if k == n - 1 && !last_named {
            out.push({at: @display reads: [src] slots: ["src"] scale: s helpers: mod.vjpost.up_helpers pixel: mod.vjpost.up_pixel})
        } else {
            out.push({at: @display name: un[k] reads: [src] slots: ["src"] scale: s helpers: mod.vjpost.up_helpers pixel: mod.vjpost.up_pixel})
        }
        src = un[k]
    }
    return out
}
mod.vjpost.levels = fn(v) {
    return max(1, min(4, floor(v)))
}

mod.vjpost.kit_blur = fn(p) {
    return mod.vjpost.pyramid(mod.vjpost.levels(p.levels), false)
}

// Tilt-shift: the pyramid mixed back by a band of focus across the frame.
mod.vjpost.kit_tiltshift = fn(p) {
    let n = mod.vjpost.levels(p.levels)
    let un = ["u0", "u1", "u2", "u3"]
    let out = mod.vjpost.pyramid(n, true)
    out.push({at: @display reads: [@color, un[n - 1]] slots: ["base", "blur"] uniforms: {focus: p.focus width: p.width}
        pixel: fn() -> vec4 {
            let base = self.base.sample(self.uv())
            let blur = self.blur.sample(self.uv())
            let w = max(self.width, 0.01)
            let band = abs(self.uv().y - clamp(self.focus, 0.0, 1.0))
            let t = smoothstep(w * 0.5, w, band)
            return vec4(mix(base.xyz, blur.xyz, t), 1.0)
        }})
    return out
}

// ---------------------------------------------------------------- hold
// FRAME LATCH: grab the frame every `beats` (0 = never on the clock) and
// on the rising edge of `trigger` above 0.5, and show it over the live
// frame at `mix`; `bands` > 1 releases rows (`axis: "h"`) or columns
// ("v", or a binding: 0 rows, 1 columns) to live as the beat phase passes them, `stagger` hashing the order.
mod.vjpost.kit_hold = fn(p) {
    // `axis`: "h" (rows) or "v" (columns), or a number or binding (0 rows,
    // 1 columns) for a hold whose direction follows a dial.
    var axis = p.axis
    if p.axis == "h" || p.axis == "rows" || p.axis == "horizontal" {
        axis = 0.0
    }
    if p.axis == "v" || p.axis == "cols" || p.axis == "columns" || p.axis == "vertical" {
        axis = 1.0
    }
    var per = 0.0
    if p.beats > 0.0 {
        per = 1.0 / min(p.beats, 64.0)
    }
    return [
        {at: @display name: "latch" history: true reads: [@color, @history] slots: ["live", "prev"]
            uniforms: {grab_t: {rise: p.trigger} grab_s: {steps: "beat" scale: per}}
            pixel: fn() -> vec4 {
                let live = self.live.sample(self.uv())
                let prev = self.prev.sample(self.uv())
                let g = max(max(self.grab_t, self.grab_s), 1.0 - self.history_ready())
                return vec4(mix(prev.xyz, live.xyz, step(0.5, g)), 1.0)
            }}
        {at: @display reads: [@color, "latch"] slots: ["live", "held"]
            uniforms: {amount: p.mix bands: p.bands stagger: p.stagger axis: axis phase: "phase"}
            pixel: fn() -> vec4 {
                let uv = self.uv()
                let live = self.live.sample(uv)
                let amount = clamp(self.amount, 0.0, 1.0)
                if amount < 0.001 {
                    return vec4(live.xyz, 1.0)
                }
                let held = self.held.sample(uv)
                let bands = max(floor(clamp(self.bands, 1.0, 256.0) + 0.5), 1.0)
                var w = amount
                if bands > 1.5 {
                    let coord = mix(uv.y, uv.x, step(0.5, self.axis))
                    let band = floor(clamp(coord, 0.0, 0.9999) * bands)
                    let n = fract(sin(band * 12.9898 + 4.1) * 43758.5453)
                    let idx = mix((band + 0.5) / bands, n, clamp(self.stagger, 0.0, 1.0))
                    w = amount * step(fract(self.phase), idx)
                }
                return vec4(mix(live.xyz, held.xyz, w), 1.0)
            }}
    ]
}

// ---------------------------------------------------------------- warps
// One fullscreen pass each, on the finished picture. `p1`, `p2` per kind;
// the beat as uniforms, the frame's time from the pass's own block.
mod.vjpost.warp_helpers = {
    src: fn(uv: vec2) -> vec4 {
        return self.color.sample(clamp(uv, vec2(0.0, 0.0), vec2(1.0, 1.0)))
    }
}
mod.vjpost.warp = fn(p, pixel) {
    return [{at: @display reads: [@color] uniforms: {p1: p.p1 p2: p.p2 beat: "beat" phase: "phase" pulse: "pulse" cyc_secs: "cycle_secs" cyc_on: "step(0.0001, cycle_secs + cycle)"}
        helpers: mod.vjpost.warp_helpers pixel: pixel}]
}

// KALEIDO: p1 segments (2..12), p2 spin speed.
mod.vjpost.kit_kaleido = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let back = vec2(1.0 / ca, 1.0)
        let tau = 6.2831853
        let segs = floor(mix(2.0, 12.0, clamp(self.p1, 0.0, 1.0)) + 0.5)
        let ang = atan2(c.y, c.x) + self.time() * self.p2 * 2.0
        let slice = tau / max(segs, 2.0)
        let folded = abs(modf(ang + slice * 100.0, slice) - slice * 0.5)
        let r = length(c)
        let w = vec2(cos(folded), sin(folded)) * r
        return self.src(w * back + vec2(0.5, 0.5))
    })
}

// MIRROR: p1 >= 0.5 folds x, else y; p2 blends.
mod.vjpost.kit_mirror = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let back = vec2(1.0 / ca, 1.0)
        let axis = step(0.5, self.p1)
        let mu = vec2(abs(c.x), c.y) * axis + vec2(c.x, abs(c.y)) * (1.0 - axis)
        return mix(self.src(uv), self.src(mu * back + vec2(0.5, 0.5)), clamp(self.p2, 0.0, 1.0))
    })
}

// CHROMA: rgb split, p1 amount, p2 angle.
mod.vjpost.kit_chroma = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let a = self.p2 * 6.2831853
        let off = vec2(cos(a), sin(a)) * self.p1 * 0.05
        return vec4(self.src(uv + off).x, self.src(uv).y, self.src(uv - off).z, 1.0)
    })
}

// PIXELATE: p1 block size (log), p2 beat snap.
mod.vjpost.kit_pixelate = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let rows = exp(mix(log(160.0), log(6.0), clamp(self.p1, 0.0, 1.0)))
        let stepped = pow(2.0, floor(log(rows) / log(2.0) + 0.5))
        let ry = max(floor(mix(rows, stepped, self.p2) + 0.5), 2.0)
        let cells = vec2(max(floor(ry * ca + 0.5), 2.0), ry)
        return self.src((floor(uv * cells) + vec2(0.5, 0.5)) / cells)
    })
}

// SWIRL: p1 twist, p2 radius.
mod.vjpost.kit_swirl = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let back = vec2(1.0 / ca, 1.0)
        let r = length(c)
        let fall = 1.0 - smoothstep(0.0, mix(0.2, 1.1, self.p2), r)
        let a = self.p1 * 6.0 * fall
        let cs = cos(a)
        let sn = sin(a)
        let w = vec2(c.x * cs - c.y * sn, c.x * sn + c.y * cs)
        return self.src(w * back + vec2(0.5, 0.5))
    })
}

// RIPPLE: p1 amplitude, p2 frequency; rides the beat pulse.
mod.vjpost.kit_ripple = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let back = vec2(1.0 / ca, 1.0)
        let r = length(c)
        let wave = sin(r * mix(6.0, 40.0, self.p2) - self.time() * 6.0)
        let dir = c / max(r, 0.0001)
        let amp = self.p1 * (0.5 + self.pulse)
        return self.src(uv + dir * back * wave * amp * 0.08)
    })
}

// GLITCH: p1 slice count, p2 jitter.
mod.vjpost.kit_glitch = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let slices = mix(4.0, 28.0, self.p1)
        let row = floor(uv.y * slices)
        let n = fract(sin(row * 12.9898 + floor(self.beat * 4.0) * 7.1) * 43758.5453)
        return self.src(vec2(uv.x + (n - 0.5) * self.p2 * 0.35, uv.y))
    })
}

// POSTERIZE: p1 levels, p2 saturation.
mod.vjpost.kit_posterize = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let s = self.src(self.uv())
        let levels = mix(2.0, 10.0, self.p1)
        let q = floor(s.xyz * levels + vec3(0.5, 0.5, 0.5)) / levels
        let g = dot(q, vec3(0.299, 0.587, 0.114))
        return vec4(mix(vec3(g, g, g), q, clamp(self.p2 * 2.0, 0.0, 2.0)), 1.0)
    })
}

// RADIAL BLUR: 8 taps toward the centre, p1 strength.
mod.vjpost.kit_radial_blur = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let back = vec2(1.0 / ca, 1.0)
        let pull = self.p1 * 0.22 * (0.4 + self.pulse)
        var acc = self.src(uv)
        for i in 1..8 {
            let f = 1.0 - pull * (float(i) / 8.0)
            acc = acc + self.src(c * f * back + vec2(0.5, 0.5))
        }
        return acc / 8.0
    })
}

// UV TUNNEL: p1 depth speed, p2 spin; the depth rides THE CYCLE's seconds
// when the document has one, else run time.
mod.vjpost.kit_warp_tunnel = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let r = length(c)
        let ang = atan2(c.y, c.x) / 6.2831853 + self.time() * self.p2 * 0.3
        let zt = mix(self.time(), self.cyc_secs, step(0.5, self.cyc_on))
        let z = 0.25 / max(r, 0.02) + zt * self.p1
        return self.src(vec2(fract(ang) * 2.0, fract(z)))
    })
}

// SHAKE: camera shake (p1) and zoom punch (p2) on the finished picture,
// pre-zoomed so an edge never shows; a pure function of time.
mod.vjpost.kit_shake = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let uv = self.uv()
        let ca = self.aspect()
        let c = vec2((uv.x - 0.5) * ca, uv.y - 0.5)
        let back = vec2(1.0 / ca, 1.0)
        let tw = modf(self.time(), 628.3185)
        let amt = clamp(self.p1, 0.0, 1.5)
        let jx = sin(tw * 41.0) * 0.6 + sin(tw * 67.3 + 1.3) * 0.4
        let jy = sin(tw * 53.1 + 0.7) * 0.6 + sin(tw * 79.7 + 2.1) * 0.4
        let rot = (sin(tw * 29.3 + 0.4) * 0.6 + sin(tw * 47.9) * 0.4) * amt * 0.035
        let off = vec2(jx, jy) * amt * 0.035
        let zoom = 1.0 / (1.0 + amt * 0.09 + clamp(self.p2, 0.0, 1.5) * 0.14)
        let cs = cos(rot)
        let sn = sin(rot)
        let rc = vec2(c.x * cs - c.y * sn, c.x * sn + c.y * cs) * zoom + off
        return self.src(rc * back + vec2(0.5, 0.5))
    })
}

// STROBE: p1 flash toward white through the picture's own colour, p2 an
// inverted-image mix.
mod.vjpost.kit_strobe = fn(p) {
    return mod.vjpost.warp(p, fn() -> vec4 {
        let s = self.src(self.uv())
        let inv = mix(s.xyz, vec3(1.0, 1.0, 1.0) - s.xyz, clamp(self.p2, 0.0, 1.0))
        let f = clamp(self.p1, 0.0, 1.5)
        return vec4(inv * (1.0 + f * 2.2) + vec3(f * 0.28, f * 0.28, f * 0.28), 1.0)
    })
}
true
"##;

#[cfg(test)]
mod tests {
    use super::super::doc::{test_cx, test_doc};
    use super::*;

    /// Compiles a pass on every shader backend.
    fn compile(vm: &mut ScriptVm, decl: &PassDecl) -> Result<(), String> {
        let obj = makepad_render_graph::program::pass_object(vm, decl)?;
        let shader = vm.value(vm.modules(), LiveId::from_str("shader")).as_object().unwrap();
        let test_compile = vm.value(shader, LiveId::from_str("test_compile_draw_source"));
        for backend in ["metal", "hlsl", "glsl", "wgsl"] {
            let b = vm.new_string_with(|_, s| s.push_str(backend));
            vm.capture_errors();
            let v = vm.call(test_compile, &[obj.into(), b, false.into()]);
            let errors = vm.take_errors();
            if !errors.is_empty() || v.is_err() {
                return Err(format!("{backend}: {}", errors.join("; ")));
            }
            let text = vm.bx.heap_ref().string_with(v, |_, s| s.to_string()).unwrap_or_default();
            if text.starts_with("ERRORS") {
                return Err(format!("{backend}: {text}"));
            }
        }
        Ok(())
    }

    fn cx() -> Cx {
        let mut cx = test_cx();
        cx.with_vm(super::super::script_mod);
        cx
    }

    /// Linear output (an HDR host): the tone pass keeps the range, every
    /// pass after it writes f16, a last `@final` pass decodes to linear
    /// light, all of it compiles and plans; switching back restores the
    /// document's own graph.
    #[test]
    fn linear_output_keeps_the_range_in_f16_and_ends_linear() {
        let mut cx = cx();
        let doc = test_doc(
            &mut cx,
            r#"{ name: "l" engine: "screen" tone: @agx post: [Glow{strength: 0.8}, Grain{amount: 0.05}, Vignette{}, FramePost{flash: "pulse"}] }"#,
        );
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let lin = linear_spec(&doc.post);
        assert_eq!(lin.passes.len(), doc.post.passes.len() + 1);
        let last = lin.passes.last().unwrap();
        assert!(last.decl.label == "linear_output" && last.decl.stage == Stage::Final && last.decl.pixel.text().contains("from_srgb"));
        for p in &lin.passes {
            if p.decl.stage != Stage::Pre {
                assert_ne!(p.decl.format(), Format::Rgba8, "{} is 8-bit", p.decl.label);
            }
            cx.with_vm(|vm| compile(vm, &p.decl)).unwrap_or_else(|e| panic!("{}: {e}", p.decl.label));
        }
        let tone = lin.passes.iter().find(|p| p.decl.label.starts_with("tone")).unwrap();
        assert!(!tone.decl.pixel.text().contains("shoulder") && !tone.decl.pixel.text().contains("clamp"));
        let mut run = PostRun::default();
        run.configure(&doc.post);
        run.set_linear_output(true);
        assert_eq!(run.spec.as_ref().unwrap().passes.len(), lin.passes.len());
        run.set_linear_output(false);
        assert_eq!(run.spec.as_ref().unwrap().passes.len(), doc.post.passes.len());
        assert!(!run.runner.is_empty());
    }

    /// Every display kit builds passes that compile (a luma-gated Glow
    /// with them), and the graph's kits in a document's `post:` do too; the
    /// display transform is always there, last of `@hdr`.
    #[test]
    fn display_kits_and_graph_kits_build_passes_that_compile() {
        let mut cx = cx();
        let kits = [
            "Feedback{p1: \"0.5 + 0.2*pulse\"}", "Glow{gate: 1 threshold: \"0.3 + 0.1*p1\" strength: {value: \"1.2 + pulse\" mul: 0.25} radius: 1}",
            "Blur{levels: 4}", "TiltShift{levels: 4}", "Hold{axis: \"v\"}", "Kaleido{p1: \"0.5 + 0.2*pulse\"}", "Mirror{}", "Chroma{}", "Pixelate{}",
            "Swirl{}", "Ripple{}", "Glitch{}", "Posterize{}", "RadialBlur{}", "WarpTunnel{}", "Shake{}", "Strobe{}",
        ];
        for chunk in kits.chunks(4) {
            let src = format!("{{ name: \"t\" engine: \"screen\" post: [{}] }}", chunk.join(", "));
            let doc = test_doc(&mut cx, &src);
            assert!(doc.warnings.is_empty(), "{chunk:?}: {:?}", doc.warnings);
            assert_eq!(doc.post.entries, chunk.len());
            let tone = doc.post.passes.last().unwrap();
            assert!(tone.decl.label.starts_with("tone") && tone.decl.stage == Stage::Hdr);
            for p in &doc.post.passes {
                cx.with_vm(|vm| compile(vm, &p.decl)).unwrap_or_else(|e| panic!("{}: {e}\n{}", p.decl.label, p.decl.pixel.text()));
            }
        }
        let doc = test_doc(
            &mut cx,
            r#"{ name: "k" engine: "screen" tone: @agx exposure: "1.0 + pulse"
                post: [Glow{strength: 0.8}, Halation{}, Aberration{amount: 3}, Grain{amount: 0.05}, Vignette{}, FramePost{flash: "pulse"},
                       Pass{at: @display reads: [@color] uniforms: {k: "bar"} pixel: fn() -> vec4 { return self.color.sample(self.uv()) * self.k }}] }"#,
        );
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.post.tone, Tone::Agx);
        for p in &doc.post.passes {
            cx.with_vm(|vm| compile(vm, &p.decl)).unwrap_or_else(|e| panic!("{}: {e}", p.decl.label));
        }
        assert!(doc.post.passes.iter().any(|p| p.decl.stage == Stage::Final));
        // Simulation state: `@pre` history passes at a fixed size, read by
        // name by the next one.
        let doc = test_doc(
            &mut cx,
            r#"{ name: "s" engine: "screen" sims: [
                Pass{at: @pre name: "state" history: true size: vec2(64, 32) format: @rgba32f reads: [@history] slots: ["prev"] uniforms: {k: "beat"}
                     pixel: fn() -> vec4 { return self.prev.sample(self.uv()) * self.history_ready() + vec4(self.k, 0.0, 0.0, 1.0) }},
                Pass{at: @pre name: "step2" reads: ["state"] pixel: fn() -> vec4 { return self.state.sample(self.uv()) }}] }"#,
        );
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let pre: Vec<_> = doc.post.passes.iter().filter(|p| p.decl.stage == Stage::Pre).collect();
        assert_eq!(pre.len(), 2);
        assert_eq!(pre[0].decl.size, Some((64, 32)));
        // Fixed-size state is bytes, not frames of the view: the history
        // pair of 64 x 32 rgba32f, and the second pass (a view-sized
        // rgba16f, one frame's half) stays in frames.
        assert_eq!(doc.post.fixed_bytes(), 2 * 64 * 32 * 16);
        // Host values: the live palette and the seed.
        let doc = test_doc(&mut cx, r#"{ name: "h" engine: "screen" post: [Pass{at: @display reads: [@color] uniforms: {tint: @col_a seed: @seed} pixel: fn() -> vec4 { return self.color.sample(self.uv()) * self.tint + vec4(self.seed) }}] }"#);
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let p = doc.post.passes.iter().find(|p| p.decl.label.contains("Pass")).unwrap();
        assert!(matches!(p.values[0], PostValue::Host(HostValue::Color(1))) && p.decl.uniforms[0].width == 4);
        assert!(matches!(p.values[1], PostValue::Host(HostValue::Seed)));
        // A list is one vector whose parts are their own values.
        let doc = test_doc(&mut cx, r#"{ name: "l" engine: "screen" post: [Pass{at: @display reads: [@color] uniforms: {par: [0.5, "beat * 2", @seed]} pixel: fn() -> vec4 { return self.color.sample(self.uv()) * vec4(self.par, 1.0) }}] }"#);
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let p = doc.post.passes.iter().find(|p| p.decl.label.contains("Pass")).unwrap();
        assert_eq!(p.decl.uniforms[0].width, 3);
        let mut sig = Signals([0.0; super::super::expr::SIG_COUNT]);
        sig.0[Signals::BEAT] = 3.0;
        let v = eval_value(&p.values[0], &mut f32::NAN.clone(), &sig, &HostValues { seed: 7.0, ..Default::default() });
        assert_eq!(v, [0.5, 6.0, 7.0, 0.0]);
        cx.with_vm(|vm| compile(vm, &p.decl)).unwrap();
        cx.with_vm(|vm| compile(vm, &p.decl)).unwrap();
        for p in &doc.post.passes {
            cx.with_vm(|vm| compile(vm, &p.decl)).unwrap_or_else(|e| panic!("{}: {e}", p.decl.label));
        }
    }

    /// Feedback and Hold are history passes (realtime only); the hold's
    /// grabs are events: a rising trigger and a beat slot boundary.
    #[test]
    fn history_kits_and_their_events() {
        let mut cx = cx();
        let doc = test_doc(&mut cx, r#"{ name: "h" engine: "screen" post: [Hold{beats: 2 trigger: "p1"}] }"#);
        assert!(doc.post.has_history());
        let mut run = PostRun::default();
        run.configure(&doc.post);
        let latch = doc.post.passes.iter().position(|p| p.decl.history).unwrap();
        let mut sig = Signals([0.0; super::super::expr::SIG_COUNT]);
        let grabs = |run: &mut PostRun, sig: &Signals| run.values(sig, &HostValues::default(), &[Stage::Display])[latch].iter().map(|v| v[0]).collect::<Vec<_>>();
        // First frame: the slot fires (the history is cold anyway); the
        // trigger is low.
        assert_eq!(grabs(&mut run, &sig), vec![0.0, 1.0]);
        sig.0[Signals::BEAT] = 1.0;
        assert_eq!(grabs(&mut run, &sig), vec![0.0, 0.0]);
        sig.0[Signals::BEAT] = 2.0;
        sig.0[Signals::P1] = 0.9;
        assert_eq!(grabs(&mut run, &sig), vec![1.0, 1.0]);
        sig.0[Signals::BEAT] = 2.5;
        assert_eq!(grabs(&mut run, &sig), vec![0.0, 0.0]);
        let plain = test_doc(&mut cx, r#"{ name: "p" engine: "screen" post: [Glow{gate: 1}] }"#);
        assert!(!plain.post.has_history());
    }

    /// Every bundled document's post reads without a warning, and every
    /// pass it makes compiles.
    #[test]
    fn every_bundled_document_post_reads_and_compiles() {
        let mut cx = cx();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/effects");
        let mut seen = std::collections::HashSet::new();
        let mut n = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("splash") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let doc = cx.with_vm(|vm| super::super::doc::EffectDoc::parse(vm, "t", &src)).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let post_warn: Vec<_> = doc.warnings.iter().filter(|w| w.contains("post") || w.contains("binding")).collect();
            assert!(post_warn.is_empty(), "{}: {post_warn:?}", path.display());
            for p in &doc.post.passes {
                if seen.insert(p.decl.program_id()) {
                    cx.with_vm(|vm| compile(vm, &p.decl)).unwrap_or_else(|e| panic!("{}: {}: {e}", path.display(), p.decl.label));
                }
            }
            n += 1;
        }
        assert!(n > 300, "{n} documents");
    }

    /// `@pointer` is a four-wide host value, the hover's (x, y, dx, dy), and a
    /// pass that reads it compiles.
    #[test]
    fn the_pointer_is_a_four_wide_host_value() {
        let mut cx = cx();
        let doc = test_doc(
            &mut cx,
            r#"{ name: "p" engine: "screen" sims: [
                Pass{at: @pre name: "trail" history: true size: vec2(8, 8) format: @rgba32f reads: [@history] slots: ["prev"] uniforms: {ptr: @pointer}
                     pixel: fn() -> vec4 { return self.prev.sample(self.uv()) * self.history_ready() + self.ptr }}] }"#,
        );
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let p = doc.post.passes.iter().find(|p| p.decl.stage == Stage::Pre).expect("the pre pass");
        assert!(matches!(p.values[0], PostValue::Host(HostValue::Pointer)));
        assert_eq!(p.decl.uniforms[0].width, 4);
        let host = HostValues { pointer: [0.25, 0.5, 0.01, -0.02], ..Default::default() };
        let sig = Signals([0.0; super::super::expr::SIG_COUNT]);
        assert_eq!(eval_value(&p.values[0], &mut f32::NAN.clone(), &sig, &host), [0.25, 0.5, 0.01, -0.02]);
        cx.with_vm(|vm| compile(vm, &p.decl)).unwrap_or_else(|e| panic!("{}: {e}", p.decl.label));
    }
}

