//! Engine kits: an effect family written as Splash (KERNELS.md §8.6).
//!
//! A family (`engine: "firefly"`) is one kit file,
//! `stage/resources/effects/kits/<family>.splash`, read at run time (and
//! compiled into the binary for shipping). Nothing about a family is Rust:
//!
//! ```text
//! // the family's draw shader, the base its documents subclass
//! mod.draw.DrawVjFxFirefly = mod.draw.DrawVjFxBase{
//!     fx_color: fn(t: float, attr: vec4, content: vec4, cmix: float) -> vec4 { ... }
//!     vertex: fn() { ... }
//!     pixel: fn() { ... }
//! }
//! {
//!     engine: "firefly"  aliases: ["fireflies"]
//!     shader: "DrawVjFxFirefly"
//!     dials: ["SYNC", "FLASH"]      // the stock dials, the documents' form
//!     backdrop: 0.45                // the content backdrop's dim (0: none)
//!     decks: 1                      // 2: deck B on tex1 (transitions)
//!     fullscreen: false             // a clip-space family (no camera)
//!     front: false                  // framed from the front (sways at the default orbit)
//!     enums: {rig: {top: 0 floor: 1}}   // string keys as numbers
//!     post: [Glow{...}]             // default post kits (a document's own replace them)
//!     sims: fn(doc) { return [Pass{at: @pre name: "swarm" history: true ..}] }  // GPU state passes
//!     bind: {state_tex: "swarm"}    // the shader's texture of that name <- that graph state
//!     mesh: Kernel{                 // the geometry (see below)
//!         count: 24000              // elements (an upper bound: an element may emit nothing)
//!         topology: @strip          // @quads | @strip | @indexed
//!         flies: param(700, 8, 4000)    // a document key of the same name sets it
//!         v: emit_buffer(12, 6)     // CubeVertex records
//!         T: table(int, [0, 1, 3])  // a constant table; `S: record({a: 0.0 b: vec3(0.0)})` a record type (`output(@S)`)
//!         element: fn(i) { ... emit(v, pos, id, normal, aux, uv, r0, r1) }
//!     }
//!     lines: Kernel{                // hairlines over the mesh (optional)
//!         count: 64
//!         seg: emit_buffer(12, 8)   // LineSegment: a, b, width, colour (linear, > 1 glows), birth
//!         element: fn(i) { emit(seg, a, b, 1.5, vec4(0.4, 0.9, 1.0, 2.0), 0.0) }
//!     }
//!     line_style: {blend: @add width: @pixels intensity: 1}
//!     frame: Kernel{                // one element, every frame: the family's levers
//!         shape: output(vec4)  flow: output(vec4)  ext: output(vec4)  ext2: output(vec4)
//!         cam_eye: output(vec4)     // (eye, fov): the family flies its own camera
//!         cam_target: output(vec4)
//!         frame_target: output(vec4) frame_height: output(f32)  // the orbit rig's framing
//!         tile: output(vec4)        // any other output: the shader's instance of that name
//!         element: fn(i) { shape[0] = vec4(sync, sharp, size, moon) ... }
//!     }
//! }
//! ```
//!
//! The `Kernel{...}` objects are compute kernels (makepad-script-compute's
//! vm_kernel): evaluated with the kit like everything else, their entry,
//! helper fns (`name: fn`, called by name) and declarations (`mod.kernel`:
//! `input`, `output`, `emit_buffer`, `param`, `record`, `table`) become
//! the kernel program, compiled once per process on a worker and run on
//! the kernel pool. `count`, `repeat`, `pre_roll` and `limit` are a number
//! or a fn of the kernel's params and `<buffer>_records` (how many records
//! a buffer holds): `count: fn() { blades + flies }`. `swap: [@a, @b]`
//! names buffers, `per_frame: @param` a param. A kernel param named like a
//! document key takes the key's value (a number, a bool as 0/1, a string
//! through `enums`), clamped to the param's range; for a param without
//! `enums` the key may also be a binding string, evaluated every frame,
//! and a building kernel (a pass, the mesh, the lines) rebuilds when a
//! bound param it reads moves, as does every kernel when a bound `seed:`
//! does (a static mesh follows a dial and costs nothing at rest); a param named like a
//! signal (`beat phase bar bpm pulse energy bass mid high p0..p11 kick snare
//! hat loud lift travel hitpulse bassn midn highn energyn drop section
//! cycle cycle_secs dt`) takes it every frame, and `time` is the kernel's
//! own; a signal a kernel reads without declaring it is such a param. A
//! param `<input>_records` (declared by the kernel) takes how many records
//! that input buffer holds. `min_x min_y min_z max_x max_y max_z` give the
//! frame kernel the built mesh's bounds. The shared kernel helpers are the
//! `vj` module (`kits/vj_std.splash`: `vj.name(..)`).
//!
//! Mesh topologies: `quads` (every four emitted vertices are one quad),
//! `strip` (an element's vertices are rows of two, left and right, joined
//! into one strip), `indexed` (the kernel also emits its own triangle
//! indices into `ix`, local to the element: 0 is its first vertex). A
//! mesh kernel that reads a signal or `time`, or says `per_frame: true`,
//! rebuilds every frame (a capacity-stable buffer); every other builds
//! once.

use makepad_script_compute_sched::kernel::KernelExt;
use super::engines::{CamPose, EngineUniforms};
use super::expr::{Expr, Signals};
use makepad_geom3d::fx_mesh::{FxMesh, VERT_FLOATS};
use makepad_script_compute_sched::admission::{JobBudget, Ledger, Origin};
use makepad_script_compute::kernel::{Access, Kernel, KernelRef, MathMode};
use makepad_script_compute::vm_kernel;
use makepad_script_compute::object::{self, CountPolicy, ImplicitParam, PreparedProgram};
use makepad_script_compute::module::Module;
use makepad_script_compute::Backend;
use makepad_widgets::makepad_script::EvalLimits;
use makepad_widgets::*;
use std::sync::{Arc, Mutex, OnceLock};

/// The kits that ship, compiled in; a development checkout reads the same
/// files fresh (see [`kit_dir`]).
pub(crate) const BUNDLED: &[(&str, &str)] = &[
    ("transition", include_str!("../../../../resources/effects/kits/transition.splash")),
    ("screen", include_str!("../../../../resources/effects/kits/screen.splash")),
    ("firefly", include_str!("../../../../resources/effects/kits/firefly.splash")),
    ("lsystem", include_str!("../../../../resources/effects/kits/lsystem.splash")),
    ("grass", include_str!("../../../../resources/effects/kits/grass.splash")),
    ("metaballs", include_str!("../../../../resources/effects/kits/metaballs.splash")),
    ("harmonograph", include_str!("../../../../resources/effects/kits/harmonograph.splash")),
    ("scope", include_str!("../../../../resources/effects/kits/scope.splash")),
    ("lasers", include_str!("../../../../resources/effects/kits/lasers.splash")),
    ("spectrum", include_str!("../../../../resources/effects/kits/spectrum.splash")),
    ("spectrogram", include_str!("../../../../resources/effects/kits/spectrogram.splash")),
    ("stockcharts", include_str!("../../../../resources/effects/kits/stockcharts.splash")),
    ("tiles", include_str!("../../../../resources/effects/kits/tiles.splash")),
    ("videomesh", include_str!("../../../../resources/effects/kits/videomesh.splash")),
    ("raymarch", include_str!("../../../../resources/effects/kits/raymarch.splash")),
    ("copperbars", include_str!("../../../../resources/effects/kits/copperbars.splash")),
    ("city", include_str!("../../../../resources/effects/kits/city.splash")),
    ("domino", include_str!("../../../../resources/effects/kits/domino.splash")),
    ("forge", include_str!("../../../../resources/effects/kits/forge.splash")),
    ("mountainjet", include_str!("../../../../resources/effects/kits/mountainjet.splash")),
    ("pipes", include_str!("../../../../resources/effects/kits/pipes.splash")),
    ("flock", include_str!("../../../../resources/effects/kits/flock.splash")),
    ("stagerig", include_str!("../../../../resources/effects/kits/stagerig.splash")),
    ("vista", include_str!("../../../../resources/effects/kits/vista.splash")),
    ("demoscene", include_str!("../../../../resources/effects/kits/demoscene.splash")),
    ("mandala", include_str!("../../../../resources/effects/kits/mandala.splash")),
    ("particles", include_str!("../../../../resources/effects/kits/particles.splash")),
    ("heightmap", include_str!("../../../../resources/effects/kits/heightmap.splash")),
    ("tunnel", include_str!("../../../../resources/effects/kits/tunnel.splash")),
    ("ribbons", include_str!("../../../../resources/effects/kits/ribbons.splash")),
    ("emitters", include_str!("../../../../resources/effects/kits/emitters.splash")),
    ("simswarm", include_str!("../../../../resources/effects/kits/simswarm.splash")),
    ("fluid", include_str!("../../../../resources/effects/kits/fluid.splash")),
    ("depthcloud", include_str!("../../../../resources/effects/kits/depthcloud.splash")),
    ("grid", include_str!("../../../../resources/effects/kits/grid.splash")),
];

/// The kits' shared kernel module (`vj.name(..)`).
const VJ_STD: &str = include_str!("../../../../resources/effects/kits/vj_std.splash");

/// The signals a kernel param may name, and where each is in [`Signals`].
const SIGNALS: &[(&str, usize)] = &[
    ("dt", Signals::DT),
    ("beat", Signals::BEAT),
    ("phase", Signals::PHASE),
    ("bar", Signals::BAR),
    ("bpm", Signals::BPM),
    ("pulse", Signals::PULSE),
    ("energy", Signals::ENERGY),
    ("bass", Signals::BASS),
    ("mid", Signals::MID),
    ("high", Signals::HIGH),
    ("p0", Signals::P0),
    ("p1", Signals::P1),
    ("p2", Signals::P2),
    ("p3", Signals::P3),
    ("p4", Signals::P4),
    ("p5", Signals::P5),
    ("p6", Signals::P6),
    ("p7", Signals::P7),
    ("p8", Signals::P8),
    ("p9", Signals::P9),
    ("p10", Signals::P10),
    ("p11", Signals::P11),
    ("p12", Signals::P12),
    ("p13", Signals::P13),
    ("p14", Signals::P14),
    ("p15", Signals::P15),
    ("p16", Signals::P16),
    ("kick", Signals::KICK),
    ("snare", Signals::SNARE),
    ("hat", Signals::HAT),
    ("loud", Signals::LOUD),
    ("lift", Signals::LIFT),
    ("travel", Signals::TRAVEL),
    ("hitpulse", Signals::HITPULSE),
    ("bassn", Signals::BASSN),
    ("midn", Signals::MIDN),
    ("highn", Signals::HIGHN),
    ("energyn", Signals::ENERGYN),
    ("drop", Signals::DROP),
    ("section", Signals::SECTION),
    ("cycle", Signals::CYCLE),
    ("cycle_secs", Signals::CYCLE_SECS),
];

/// The mesh bounds the frame kernel may read.
const BOUNDS: &[&str] = &["min_x", "min_y", "min_z", "max_x", "max_y", "max_z"];

/// What the kit prepends to its text for the VM: the draw-shader prelude
/// and the kernel declarations (before its first line, so its lines keep
/// their numbers).
const KIT_PRELUDE: &str = "use mod.prelude.widgets_internal.* use mod.draw use mod.geom use mod.shared.* use mod.vjpost_types.* use mod.kernel.* use mod.vjkit.*; ";

/// The host's side of the kernels (kit_glue.splash: `mod.vjkit`).
const KIT_GLUE: &str = include_str!("kit_glue.splash");

// ---------------------------------------------------------------------------
// A kit's kernels, from its `Kernel{..}` objects
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Topology {
    Quads,
    Strip,
    Indexed,
}

/// The fields of a `Kernel{..}` that are the host's, not the kernel's.
const HOST_FIELDS: &[&str] = &["count", "repeat", "pre_roll", "limit", "swap", "topology", "per_frame"];

/// A kernel program made from the kit's values, compiled on first use.
pub struct Program {
    source: PreparedProgram,
    compiled: OnceLock<Result<KernelRef, String>>,
}

impl Program {
    fn new(source: PreparedProgram) -> Self {
        Self { source, compiled: OnceLock::new() }
    }

    /// The compiled kernel (kits are warmed on a worker when they
    /// register); errors name the kit's file, line and column.
    pub fn kernel(&self) -> Result<&KernelRef, &String> {
        self.compiled
            .get_or_init(|| {
                let vj_std = kit_text("vj_std", VJ_STD);
                let modules = [Module { path: "vj", source: &vj_std }];
                let mut result = self.source.compile(Backend::Native, &modules);
                result.take_kernel().ok_or_else(|| result.messages())
            })
            .as_ref()
    }
}

/// A count (`count`, `repeat`, `pre_roll`, `limit`): a number, or a fn of
/// the kernel's params and `<buffer>_records` (run as a one-element kernel).
pub enum Count {
    Num(f64),
    Fn { program: Program, records: Vec<String> },
}

/// One `Kernel{..}` of a kit.
pub struct KitKernel {
    program: Program,
    /// Elements: an upper bound.
    pub count: Count,
    /// Runs of the pass each time it runs, and on its first run
    /// (`pre_roll`, a stateful pass's warm-up).
    pub repeat: Count,
    pub pre_roll: Option<Count>,
    /// A buffer pair swapped after every run (read `a`, write `b`: `a`
    /// holds the newest after).
    pub swap: Option<(String, String)>,
    /// With `swap`: the most records the swapped-in buffer may hold; a run
    /// that emits more is dropped and the repeats stop (an L-system's
    /// budget: the last generation that fits stays).
    pub limit: Option<Count>,
    pub topology: Topology,
    /// Rebuilt every frame (said so, or it reads a signal or `time`).
    pub per_frame: bool,
    /// `per_frame: @param`: every frame only while that param (the
    /// document's value) is nonzero, else once.
    pub per_frame_when: Option<String>,
}

impl KitKernel {
    pub fn kernel(&self) -> Result<&KernelRef, &String> {
        self.program.kernel()
    }

    /// Every program of the kernel: its own and its counts'.
    fn programs(&self) -> impl Iterator<Item = &Program> {
        [Some(&self.count), Some(&self.repeat), self.pre_roll.as_ref(), self.limit.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|c| match c {
                Count::Fn { program, .. } => Some(program),
                Count::Num(_) => None,
            })
            .chain(std::iter::once(&self.program))
    }
}

/// An object's own fields, in the order written.
fn fields_of(vm: &ScriptVm, o: ScriptObject) -> Vec<(String, ScriptValue)> {
    let mut out = Vec::new();
    vm.heap().object_map_iter_ordered(o, |k, v| {
        if let Some(k) = k.as_id() {
            out.push((k.to_string(), v));
        }
    });
    out
}

fn glue_fn(vm: &ScriptVm, name: &str) -> Result<ScriptObject, String> {
    let m = vm.heap().value(vm.modules(), live_id!(vjkit).into(), NoTrap).as_object().ok_or("mod.vjkit is not registered")?;
    vm.heap().value(m, LiveId::from_str(name).into(), NoTrap).as_object().ok_or_else(|| format!("kit_glue.splash has no `{name}`"))
}

/// The kernel `name: Kernel{..}` of a kit (the object `o`): its
/// declarations, its entry, its helper fns (bound by name) and the host's
/// fields. A signal or mesh bound the kernel reads without declaring it is
/// a param the host sets.
fn read_kernel(vm: &ScriptVm, name: &str, o: ScriptObject) -> Result<KitKernel, String> {
    let at = |field: &str, e: String| format!("Kernel `{name}`.{field}: {e}");
    let implicit: Vec<ImplicitParam<'_>> = SIGNALS.iter().map(|s| (s.0, true)).chain(BOUNDS.iter().map(|s| (*s, false))).map(|(name, per_frame)| ImplicitParam { name, default: 0.0, min: -1000000000.0, max: 1000000000.0, per_frame }).collect();
    let mut compiled = object::prepare_object(vm, o, name, HOST_FIELDS, &implicit, &["time"], CountPolicy {
        fields: &["count", "repeat", "pre_roll", "limit"], entry: glue_fn(vm, "count_entry")?, output: "kit_n", binding: "kit_count", record_suffix: "_records",
    }, MathMode::Fast);
    if compiled.error_count() > 0 { return Err(compiled.messages()); }
    let source = compiled.take_program().expect("successful object preparation owns its program");
    let mut out = KitKernel { program: Program::new(source), count: Count::Num(1.0), repeat: Count::Num(1.0), pre_roll: None, swap: None, limit: None, topology: Topology::Quads, per_frame: compiled.per_frame(), per_frame_when: None };
    let mut count = |field: &str| -> Count {
        let index = compiled.count_index(field).expect("the prepared host count field exists");
        if let Some(n) = compiled.count_value(index) { return Count::Num(n); }
        let records = (0..compiled.record_count(index)).map(|i| compiled.record(index, i).to_string()).collect();
        Count::Fn { program: Program::new(compiled.take_count_program(index).expect("one host consumes each count program")), records }
    };
    let host = fields_of(vm, o).into_iter().filter(|(key, _)| HOST_FIELDS.contains(&key.as_str()));
    for (key, v) in host {
        match key.as_str() {
            "count" => out.count = count(&key),
            "repeat" => out.repeat = count(&key),
            "pre_roll" => out.pre_roll = Some(count(&key)),
            "limit" => out.limit = Some(count(&key)),
            "swap" => {
                let pair = v.as_array().map(|a| (0..vm.heap().array_len(a)).filter_map(|i| vm.heap().array_index(a, i, NoTrap).as_id()).map(|id| id.to_string()).collect::<Vec<_>>());
                match pair.as_deref() {
                    Some([a, b]) => out.swap = Some((a.clone(), b.clone())),
                    _ => return Err(at("swap", "two buffer names, `swap: [@cur, @next]`".into())),
                }
            }
            "topology" => {
                out.topology = match v.as_id().map(|id| id.to_string()).as_deref() {
                    Some("quads") => Topology::Quads,
                    Some("strip") => Topology::Strip,
                    Some("indexed") => Topology::Indexed,
                    _ => return Err(at("topology", "@quads, @strip or @indexed".into())),
                }
            }
            _ => {
                if let Some(b) = v.as_bool() {
                    out.per_frame = b;
                } else if let Some(param) = v.as_id() {
                    out.per_frame = true;
                    out.per_frame_when = Some(param.to_string());
                } else {
                    return Err(at("per_frame", "true, false or a param (@name): every frame while it is nonzero".into()));
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The registry
// ---------------------------------------------------------------------------

/// One family, as its kit declares it.
pub struct KitDef {
    pub engine: String,
    /// The engine name for hosts that keep a `&'static str` (one small
    /// string per registration).
    pub static_name: &'static str,
    pub aliases: Vec<String>,
    /// The family's draw shader in `mod.draw` (the base its documents
    /// subclass).
    pub shader: LiveId,
    /// Stock dials: (label, user slot, rest), in list order; the slot is
    /// never p3, the host's lever.
    pub dials: Vec<(String, usize, f32)>,
    pub backdrop: f32,
    /// 2: the family composites both decks (deck B on `tex1`).
    pub decks: usize,
    /// A clip-space family: no camera, no framing.
    pub fullscreen: bool,
    /// Framed from the front with a slow sway at the default orbit (the
    /// audio-geometry families read edge-on otherwise).
    pub front: bool,
    /// String keys as numbers: (key, [(word, value)]).
    pub enums: Vec<(String, Vec<(String, f32)>)>,
    /// Document keys read under another param name: (key, param), for a
    /// key a kernel cannot use as a name (`count`).
    pub keys: Vec<(String, String)>,
    /// Kernels run before `mesh`, in the kit's order (buffers chained by
    /// name; `mesh` may read them).
    pub passes: Vec<(String, KitKernel)>,
    pub mesh: Option<KitKernel>,
    pub frame: Option<KitKernel>,
    /// `lines: Kernel{ seg: emit_buffer(12, n) .. }`: hairlines drawn over
    /// the mesh (makepad-render-lines), a `LineSegment` record each
    /// (a, b, width, colour, birth), with the kit's `line_style`.
    pub lines: Option<KitKernel>,
    pub line_style: makepad_render_lines::LineStyle,
    /// Default texts of the string keys a kernel reads as `input(u32)`.
    pub texts: Vec<(String, String)>,
    /// `bind: {state_tex: "swarm"}`: the draw shader's texture of that
    /// name gets the graph state (a `sims:` pass) of that name each frame.
    pub binds: Vec<(LiveId, String)>,
    /// The kit object declares `sims:` (GPU state passes).
    pub sims: bool,
    /// `script: {call buffer max live fields}`: records the host packs
    /// each frame from the document's own function (kit_script.rs).
    pub script: Option<super::kit_script::KitScript>,
    /// Who wrote the kernels: `Host` for a bundled kit's text, `Livecode`
    /// for a kit file edited in a checkout or a kit in progress (its
    /// kernels run under the untrusted ticket, whatever the document).
    pub origin: Origin,
    pub file: String,
}

impl KitDef {
    pub fn is_named(&self, name: &str) -> bool {
        self.engine == name || self.aliases.iter().any(|a| a == name)
    }

    /// The kit keeps GPU simulation state (`sims:` history passes):
    /// realtime only.
    pub fn has_sims(&self) -> bool {
        self.sims
    }

    /// The per-frame CPU cost class, for admission.
    pub fn per_frame(&self) -> bool {
        self.mesh.as_ref().is_some_and(|m| m.per_frame) || self.passes.iter().any(|p| p.1.per_frame)
    }

    fn kernels(&self) -> impl Iterator<Item = &KitKernel> {
        self.passes.iter().map(|p| &p.1).chain(self.mesh.iter()).chain(self.frame.iter()).chain(self.lines.iter())
    }
}

struct Registry {
    kits: Vec<Arc<KitDef>>,
    /// (engine, text) of the last registration, for reload on change.
    texts: Vec<(String, String)>,
    errors: Vec<(String, String)>,
}

fn registry() -> &'static Mutex<Registry> {
    static R: OnceLock<Mutex<Registry>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Registry { kits: Vec::new(), texts: Vec::new(), errors: Vec::new() }))
}

/// Where a development checkout keeps the kit files: read fresh, so an
/// edited kit reloads without a rebuild. `None` in a shipped build and in
/// the browser.
#[cfg(target_arch = "wasm32")]
fn kit_dir() -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn kit_dir() -> Option<std::path::PathBuf> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/effects/kits");
    dir.is_dir().then_some(dir)
}

/// The kit's text: the checkout's file when there is one, else the
/// bundled copy.
fn kit_text(engine: &str, bundled: &str) -> String {
    kit_dir()
        .and_then(|d| std::fs::read_to_string(d.join(format!("{engine}.splash"))).ok())
        .unwrap_or_else(|| bundled.to_string())
}

/// Registers every kit (the draw shaders into `mod.draw`, the kit objects
/// into `mod.vjkits`), then compiles their kernels on a worker. Call after
/// the fx shaders are registered.
pub fn register_kits(vm: &mut ScriptVm) {
    install_glue(vm);
    for (engine, text) in kit_texts() {
        register_one(vm, &engine, &text);
    }
    let kits = registry().lock().unwrap_or_else(|e| e.into_inner()).kits.clone();
    // A warm-up on the compute pool: where no worker can start (a
    // single-threaded wasm build) each kernel compiles when it is first
    // used instead.
    use makepad_script_compute_sched::sched::Executor;
    makepad_script_compute_sched::sched::ThreadExecutor::shared().spawn(std::sync::Arc::new(move || {
        for kit in &kits {
            for k in kit.kernels() {
                for p in k.programs() {
                    let _ = p.kernel();
                }
            }
        }
    }));
}

/// `mod.kernel` (the kernel declarations) and `mod.vjkit` (the host's
/// side of the kernels), once per VM, before the kits evaluate.
fn install_glue(vm: &mut ScriptVm) {
    if vm.heap().value(vm.modules(), live_id!(vjkit).into(), NoTrap).as_object().is_some() {
        return;
    }
    vm_kernel::script_mod(vm, &[]);
    vm.capture_errors();
    vm.eval(ScriptMod::new("", "", "vj_fx/kit_glue.splash", 0, 0, &KIT_GLUE, &[]));
    for e in vm.take_errors() {
        log!("vj kits: kit_glue.splash: {e}");
    }
}

/// Re-registers the kits whose checkout file changed since they were
/// read (a document load calls it; cheap when nothing changed).
pub fn refresh(vm: &mut ScriptVm) {
    if kit_dir().is_none() {
        return;
    }
    for (engine, text) in kit_texts() {
        let same = registry().lock().unwrap_or_else(|e| e.into_inner()).texts.iter().any(|(e, t)| *e == engine && *t == text);
        if !same {
            register_one(vm, &engine, &text);
        }
    }
}

/// Every kit's (engine, text): the bundled ones (the checkout's file when
/// there is one).
fn kit_texts() -> Vec<(String, String)> {
    BUNDLED.iter().map(|(e, t)| (e.to_string(), kit_text(e, t))).collect()
}

/// A kit's code is the host's only as the bundled text of that engine.
fn kit_origin(engine: &str, text: &str) -> Origin {
    if BUNDLED.iter().any(|(e, t)| *e == engine && *t == text) {
        Origin::Host
    } else {
        Origin::Livecode
    }
}

fn register_one(vm: &mut ScriptVm, engine: &str, text: &str) {
    install_glue(vm);
    let file = format!("kits/{engine}.splash");
    let result = parse_kit(vm, engine, text, &file);
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    reg.texts.retain(|(e, _)| e != engine);
    reg.texts.push((engine.to_string(), text.to_string()));
    reg.errors.retain(|(e, _)| e != engine);
    match result {
        Ok(def) => {
            reg.kits.retain(|k| k.engine != engine);
            reg.kits.push(Arc::new(def));
        }
        Err(err) => {
            log!("vj kit {engine}: {err}");
            reg.errors.push((engine.to_string(), err));
        }
    }
}

/// The draw shader a bundled kit names for `engine` (or an alias), read
/// from the kit text without a VM (the colours-used rule's lookup).
pub fn bundled_shader(engine: &str) -> Option<&'static str> {
    let quoted = format!("\"{engine}\"");
    BUNDLED.iter().find_map(|(_, text)| {
        let named = text.lines().any(|l| {
            let l = l.trim_start();
            (l.starts_with("engine:") || l.starts_with("aliases:")) && l.contains(&quoted)
        });
        if !named {
            return None;
        }
        let line = text.lines().find(|l| l.trim_start().starts_with("shader: \""))?;
        let at = line.find('"')? + 1;
        let end = at + line[at..].find('"')?;
        Some(&line[at..end])
    })
}

/// A kit's geometry engine for a host that only builds meshes (motion3d's
/// EngineGeometry): the kit of `engine` (registered in `vm`, which has
/// `crate::script_mod`, when it is not yet) with the given params and texts
/// (a kit's own `texts:` defaults are its documents', so a text input
/// needs its text here). Its levers and camera come from the frame kernel;
/// no shader, dials or script.
pub fn headless(vm: &mut ScriptVm, engine: &str, params: &[(&str, f32)], texts: &[(&str, &str)], seed: u32) -> Result<KitEngine, String> {
    if find(engine).is_none() {
        let (_, text) = kit_texts().into_iter().find(|(e, _)| e == engine).ok_or_else(|| format!("no kit `{engine}`"))?;
        register_one(vm, engine, &text);
    }
    let def = find(engine).ok_or_else(|| kit_error(engine).unwrap_or_else(|| format!("no kit `{engine}`")))?;
    Ok(KitEngine::headless(def, params, texts, seed))
}

/// Whether the bundled kit of `engine` (or an alias) keeps GPU simulation
/// state (a top-level `sims:`), read from its text without a VM (admission
/// and seek refusals of a library listing).
pub fn bundled_has_sims(engine: &str) -> bool {
    let quoted = format!("\"{engine}\"");
    BUNDLED.iter().any(|(_, text)| {
        text.lines().any(|l| {
            let l = l.trim_start();
            (l.starts_with("engine:") || l.starts_with("aliases:")) && l.contains(&quoted)
        }) && text.lines().any(|l| l.starts_with("    sims:"))
    })
}

/// The most GPU state, in bytes, the bundled kit of `engine` (or an alias)
/// can keep at a fixed pixel size: its top-level `sim_bytes:` (the `sims:`
/// passes at the largest sizes the kit's own clamps allow), read from its
/// text without a VM. 0 for a kit without simulation state.
pub fn bundled_sim_bytes(engine: &str) -> u64 {
    let quoted = format!("\"{engine}\"");
    BUNDLED.iter()
        .find(|(_, text)| text.lines().any(|l| {
            let l = l.trim_start();
            (l.starts_with("engine:") || l.starts_with("aliases:")) && l.contains(&quoted)
        }))
        .and_then(|(_, text)| text.lines().find_map(|l| {
            l.strip_prefix("    sim_bytes:")?.split("//").next()?.trim().replace('_', "").parse().ok()
        }))
        .unwrap_or(0)
}

/// The default `post:` of the bundled kit of `engine` (or an alias), read
/// from its text without a VM: what a document that writes no `post:` of
/// its own runs, for the render targets reserved before it is parsed.
pub fn bundled_default_post(engine: &str) -> Vec<super::admit::PostFact> {
    let quoted = format!("\"{engine}\"");
    BUNDLED.iter()
        .find(|(_, text)| text.lines().any(|l| {
            let l = l.trim_start();
            (l.starts_with("engine:") || l.starts_with("aliases:")) && l.contains(&quoted)
        }))
        .map(|(_, text)| super::admit::scan(text).post)
        .unwrap_or_default()
}

/// The content backdrop dim of the kit drawing with `shader` (0: none).
pub fn backdrop_of(shader: LiveId) -> f32 {
    registry().lock().unwrap_or_else(|e| e.into_inner()).kits.iter().find(|k| k.shader == shader).map(|k| k.backdrop).unwrap_or(0.0)
}

/// The kit for an engine name or alias.
pub fn find(name: &str) -> Option<Arc<KitDef>> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).kits.iter().find(|k| k.is_named(name)).cloned()
}

/// Why the kit of `engine` did not register, if it did not.
pub fn kit_error(engine: &str) -> Option<String> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).errors.iter().find(|(e, _)| e == engine).map(|(_, err)| err.clone())
}

/// The engine names of every registered kit (its aliases after it).
pub fn engine_names() -> Vec<String> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).kits.iter().map(|k| k.engine.clone()).collect()
}

/// The kit object of `engine` in the VM (`mod.vjkits.<engine>`): the
/// values a host reads beside the kit's own (`post`).
pub fn kit_object(vm: &mut ScriptVm, engine: &str) -> Option<ScriptObject> {
    let modules = vm.modules();
    let kits = vm.heap().value(modules, live_id!(vjkits).into(), NoTrap).as_object()?;
    vm.heap().value(kits, LiveId::from_str(engine).into(), NoTrap).as_object()
}

/// The kit's `line_style: {blend: @add width: @pixels intensity: 1 dash: 0
/// gap: 0 round_caps: true fade: vec2(near, far)}` (world lines, the kit's
/// camera; colours linear and may exceed 1).
fn read_line_style(r: &mut super::doc::Reader) -> makepad_render_lines::LineStyle {
    use makepad_render_lines::{Blend, LineStyle, WidthUnit};
    let mut style = LineStyle::default();
    let Some(o) = r.value(live_id!(line_style)).as_object() else { return style };
    let outer = r.obj;
    r.obj = o;
    let word = |r: &mut super::doc::Reader, key: LiveId| r.value(key).as_id().map(|id| id.to_string()).or_else(|| r.string(key));
    match word(r, live_id!(blend)).as_deref() {
        Some("add") => style.blend = Blend::Add,
        Some("max") => style.blend = Blend::Max,
        _ => {}
    }
    if word(r, live_id!(width)).as_deref() == Some("world") {
        style.width_unit = WidthUnit::World;
    }
    style.intensity = r.f32(live_id!(intensity), 1.0);
    style.dash = r.f32(live_id!(dash), 0.0);
    style.gap = r.f32(live_id!(gap), 0.0);
    if let Some(b) = r.value(live_id!(round_caps)).as_bool() {
        style.round_caps = b;
    }
    let fade = r.vec3(live_id!(fade), vec3f(0.0, 0.0, 0.0));
    style.fade = (fade.x, fade.y);
    r.obj = outer;
    style
}

fn parse_kit(vm: &mut ScriptVm, engine: &str, text: &str, file: &str) -> Result<KitDef, String> {
    let vm_text = format!("{KIT_PRELUDE}{text}");
    let content = LiveId(LiveId::SEED).bytes_append(text.as_bytes());
    vm.capture_errors();
    let script_mod = ScriptMod::new("", "", &format!("vjkit://{engine}/{:016x}", content.0), 0, 0, &vm_text, &[]);
    let (value, _) = vm.eval_bounded(&EvalLimits::DOC_LOAD, |vm| vm.eval(script_mod));
    let errors = vm.take_errors();
    if value.is_err() || !errors.is_empty() {
        return Err(if errors.is_empty() { "the kit did not evaluate".to_string() } else { errors.join("; ") });
    }
    let Some(obj) = value.as_object() else {
        return Err("a kit ends with one { … } object".to_string());
    };
    // mod.vjkits.<engine> = the kit object.
    let modules = vm.modules();
    let kits = match vm.heap().value(modules, live_id!(vjkits).into(), NoTrap).as_object() {
        Some(k) => k,
        None => {
            let k = vm.heap_mut().new_object();
            vm.heap_mut().set_value(modules, live_id!(vjkits).into(), k.into(), NoTrap);
            k
        }
    };
    vm.heap_mut().set_value(kits, LiveId::from_str(engine).into(), obj.into(), NoTrap);

    let mut r = super::doc::Reader { vm, obj, warnings: Vec::new() };
    let name = r.string(live_id!(engine)).unwrap_or_else(|| engine.to_string());
    let aliases = r.string_list(live_id!(aliases));
    let shader = r.string(live_id!(shader)).ok_or("a kit names its draw shader: shader: \"DrawVjFx…\"")?;
    let shader = LiveId::from_str(&shader);
    // The stock dials read as a document's do (`Reader::dials`): a name
    // drives the slot of its place (p0, p1, p2, p4 …), an object its
    // `bind` or its place. A bad entry is skipped quietly here; a kit is
    // not refused for one.
    let dials = {
        let mut d = super::doc::Reader { vm: r.vm, obj: r.obj, warnings: Vec::new() };
        d.dials(live_id!(dials)).into_iter().map(|dial| (dial.label, dial.index, dial.default)).collect()
    };
    let backdrop = r.f32(live_id!(backdrop), 0.0).clamp(0.0, 1.0);
    let decks = r.usize(live_id!(decks), 1).clamp(1, 2);
    let fullscreen = r.value(live_id!(fullscreen)).as_bool().unwrap_or(false);
    let front = r.value(live_id!(front)).as_bool().unwrap_or(false);
    let mut enums = Vec::new();
    if let Some(eo) = r.value(live_id!(enums)).as_object() {
        let mut keys = Vec::new();
        r.vm.heap().object_map_iter_ordered(eo, |k, v| keys.push((k, v)));
        for (k, v) in keys {
            let Some(key) = k.as_id() else { continue };
            let Some(words) = v.as_object() else { continue };
            let mut pairs = Vec::new();
            let mut entries = Vec::new();
            r.vm.heap().object_map_iter_ordered(words, |w, n| entries.push((w, n)));
            for (w, n) in entries {
                let (Some(word), Some(n)) = (w.as_id(), n.as_number()) else { continue };
                pairs.push((word.as_string(|s| s.unwrap_or_default().to_string()), n as f32));
            }
            enums.push((key.as_string(|s| s.unwrap_or_default().to_string()), pairs));
        }
    }
    let mut keys = Vec::new();
    if let Some(ko) = r.value(live_id!(keys)).as_object() {
        let mut pairs = Vec::new();
        r.vm.heap().object_map_iter_ordered(ko, |k, v| pairs.push((k, v)));
        for (k, v) in pairs {
            let Some(key) = k.as_id() else { continue };
            let Some(param) = r.vm.heap_mut().cast_to_owned_string(v, "kit keys") else { continue };
            keys.push((key.as_string(|s| s.unwrap_or_default().to_string()), param));
        }
    }
    if !r.warnings.is_empty() {
        return Err(r.warnings.join("; "));
    }
    let mut texts = Vec::new();
    if let Some(to) = r.value(live_id!(texts)).as_object() {
        let mut pairs = Vec::new();
        r.vm.heap().object_map_iter_ordered(to, |k, v| pairs.push((k, v)));
        for (k, v) in pairs {
            let Some(key) = k.as_id() else { continue };
            let key = key.as_string(|s| s.unwrap_or_default().to_string());
            let text = if let Some(t) = r.vm.heap_mut().cast_to_owned_string(v, "kit texts") {
                t
            } else {
                let mut sub = super::doc::Reader { vm: r.vm, obj: to, warnings: Vec::new() };
                sub.string_list(LiveId::from_str(&key)).join("\n")
            };
            texts.push((key, text));
        }
    }
    let sims = !r.value(live_id!(sims)).is_nil();
    let mut binds = Vec::new();
    if let Some(bo) = r.value(live_id!(bind)).as_object() {
        let mut pairs = Vec::new();
        r.vm.heap().object_map_iter_ordered(bo, |k, v| pairs.push((k, v)));
        for (k, v) in pairs {
            let Some(slot) = k.as_id() else { continue };
            let Some(state) = r.vm.heap_mut().cast_to_owned_string(v, "kit bind") else { continue };
            binds.push((slot, state));
        }
    }
    let line_style = read_line_style(&mut r);
    let mut mesh = None;
    let mut frame = None;
    let mut lines = None;
    let mut passes = Vec::new();
    // The kernels: the kit's `name: Kernel{..}` fields, in the order written.
    let kernel_proto = glue_fn(r.vm, "Kernel")?;
    let mut kernels = Vec::new();
    for (field, v) in fields_of(r.vm, obj) {
        let Some(o) = v.as_object() else { continue };
        if r.vm.heap().proto(o).as_object() == Some(kernel_proto) {
            kernels.push((field.clone(), read_kernel(r.vm, &field, o).map_err(|e| format!("{file}: {e}"))?));
        }
    }
    for (field, k) in kernels {
        match field.as_str() {
            "mesh" => mesh = Some(k),
            "frame" => frame = Some(k),
            "lines" => lines = Some(k),
            _ if mesh.is_some() => return Err(format!("{file}: kernel `{field}` after `mesh`: a pass comes before the mesh it feeds")),
            _ => passes.push((field, k)),
        }
    }
    let static_name: &'static str = Box::leak(name.clone().into_boxed_str());
    let script = super::kit_script::KitScript::parse(&mut r)?;
    Ok(KitDef { engine: name, static_name, aliases, shader, dials, backdrop, decks, fullscreen, front, enums, keys, passes, mesh, frame, lines, line_style, texts, binds, sims, script, origin: kit_origin(engine, text), file: file.to_string() })
}

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// What the frame kernel said this frame.
#[derive(Clone, Default)]
pub struct KitFrame {
    pub shape: Vec4f,
    pub flow: Vec4f,
    pub ext: Vec4f,
    pub ext2: Vec4f,
    pub cam: Option<CamPose>,
    /// (target, distance, eye height) for the orbit rig.
    pub framing: Option<(Vec3f, f32, f32)>,
    /// Every other output: the shader's instance of that name.
    pub instances: Vec<(LiveId, [f32; 4], usize)>,
}

/// What the kernels an untrusted document (or a kit that is not bundled)
/// drives may run, counted in ops (the units every kernel counts as it
/// runs: the same on every machine, at any load): in all, when its engine
/// builds (on a worker, once per load) ...
/// (the bundled kits' largest build counts 7.7e9 ops, their largest frame
/// 1.9e9: both budgets keep about four times that)
pub const UNTRUSTED_BUILD: u64 = 1 << 35;
/// ... and in each frame after (a stateful pass, a per-frame mesh, the
/// frame kernel). A kernel stops once the regen's count passes it, and an
/// engine stopped so runs no more kernels.
pub const UNTRUSTED_FRAME: u64 = 1 << 33;
/// Admission's static worst case (every loop at its bound, every host call
/// at its largest input) is far above what realistic kits run, so it only
/// refuses the absurd before anything runs: a job's worst case over this
/// ...
pub const UNTRUSTED_CEILING: u64 = 1 << 40;
/// ... or one element's over this (how much runs between two looks at the
/// count).
pub const UNTRUSTED_ELEMENT: u64 = 1 << 27;

/// The ledger untrusted effect kernels are admitted against: the device's
/// limits with the bounds above (the effect kernels' own share).
fn untrusted_ledger() -> &'static Ledger {
    static L: OnceLock<Ledger> = OnceLock::new();
    L.get_or_init(|| {
        let mut limits = Ledger::device().limits();
        limits.element_work = UNTRUSTED_ELEMENT;
        limits.untrusted_worst_case = UNTRUSTED_CEILING;
        limits.untrusted_job_work = UNTRUSTED_BUILD;
        limits.max_in_flight = limits.max_in_flight.max(UNTRUSTED_BUILD * 4);
        limits.max_untrusted_in_flight = UNTRUSTED_BUILD * 4;
        Ledger::new(limits)
    })
}

/// A family running from its kit. Plain owned data (no VM, no `Cx`): a
/// host may build it on a worker.
pub struct KitEngine {
    pub def: Arc<KitDef>,
    /// Document keys that name a kernel param: (name, value).
    pub params: Vec<(String, f32)>,
    /// Document texts a kernel reads as `input(u32)`: (name, char codes).
    pub texts: Vec<(String, Vec<u32>)>,
    pub seed: u32,
    /// 2: this document composites both decks (the kit's `decks`, or the
    /// document's own `decks:` key).
    pub decks: usize,
    built: bool,
    bounds: [f32; 6],
    pub out: KitFrame,
    /// The kit's hairlines: packed `LineSegment` records (12 floats each),
    /// refilled when `lines` runs.
    pub lines: Vec<f32>,
    /// The first kernel failure (compile or run), for the host's status.
    pub error: Option<String>,
    /// A repeated pass stopped at its `limit`.
    pub truncated: bool,
    /// Who wrote the document driving the kernels (its params set their
    /// counts, repeats and texts). Anything but `Host` (a bundled
    /// document), or kernels of a kit that is not bundled
    /// ([`KitDef::origin`]), run admitted and under a counted budget
    /// (`run_kernel`; [`UNTRUSTED_BUILD`]).
    pub origin: Origin,
    /// The kit's `script:` records are consumed each frame (not for a
    /// headless engine).
    script: bool,
    /// This regen's budget and the ops it has left (untrusted runs).
    budget: u64,
    left: std::cell::Cell<u64>,
    /// The ops this regen's kernels counted (the host's stats line).
    pub counted: std::cell::Cell<u64>,
    /// The passes' buffers by name (kept across frames: a stateful pass's
    /// state), and how many records each emit buffer holds.
    buffers: std::collections::HashMap<String, Vec<u32>>,
    emitted: std::collections::HashMap<String, usize>,
    scratch: std::collections::HashMap<String, Vec<u32>>,
    /// The document's bound kernel params, and its bound `seed:`.
    bindings: Vec<ParamBinding>,
    seed_binding: Option<Expr>,
}

/// A document value as a kernel param: a number, a bool as 0/1, a word
/// through the kit's `enums`, or (for a param without `enums`) a binding
/// string, evaluated every frame ([`ParamBinding`]).
enum ParamValue {
    Number(f32),
    Bound(Expr),
}

fn param_value(def: &KitDef, r: &mut super::doc::Reader, key: LiveId, param: &str, default: f32) -> Option<ParamValue> {
    let v = r.value(key);
    if v.is_nil() {
        return None;
    }
    if let Some(b) = v.as_bool() {
        return Some(ParamValue::Number(if b { 1.0 } else { 0.0 }));
    }
    if v.is_string_like() {
        let word = r.string(key).unwrap_or_default();
        let Some(table) = def.enums.iter().find(|(k, _)| *k == param) else {
            return match Expr::compile(&word) {
                Ok(e) => Some(ParamValue::Bound(e)),
                Err(e) => {
                    r.warnings.push(format!("{param}: {e}"));
                    None
                }
            };
        };
        return match table.1.iter().find(|(w, _)| *w == word) {
            Some((_, n)) => Some(ParamValue::Number(*n)),
            None => {
                let words: Vec<_> = table.1.iter().map(|(w, _)| w.as_str()).collect();
                r.warnings.push(format!("{param}: '{word}' unknown ({})", words.join("/")));
                None
            }
        };
    }
    Some(ParamValue::Number(r.f32(key, default)))
}

/// A kernel param the document binds (`blobs: "5 + 3 * step(0.5, p1)"`):
/// evaluated every frame before the kernels run. A param a building kernel
/// reads (a pass, the mesh, the lines: everything but the frame kernel)
/// rebuilds the engine, as on its first frame, when its value moves, so a
/// static mesh can follow a dial and costs nothing while the dial rests.
struct ParamBinding {
    name: String,
    expr: Expr,
    build: bool,
}

impl KitEngine {
    /// Reads the document keys the kit's kernels take.
    pub(crate) fn from_doc(def: Arc<KitDef>, r: &mut super::doc::Reader, seed: u64) -> KitEngine {
        let mut params: Vec<(String, f32)> = Vec::new();
        let mut bindings: Vec<ParamBinding> = Vec::new();
        let mut texts: Vec<(String, Vec<u32>)> = Vec::new();
        let mut produced: Vec<String> = Vec::new();
        for k in def.kernels() {
            let kernel = match k.kernel() {
                Ok(kernel) => kernel,
                Err(e) => {
                    r.warnings.push(format!("kit {}: {e}", def.engine));
                    continue;
                }
            };
            for p in kernel.param_views() {
                if params.iter().any(|(n, _)| *n == p.name) || SIGNALS.iter().any(|s| s.0 == p.name) || BOUNDS.contains(&p.name) {
                    continue;
                }
                if bindings.iter().any(|b: &ParamBinding| b.name == p.name) {
                    continue;
                }
                let doc_key = def.keys.iter().find(|(_, param)| *param == p.name).map(|(k, _)| k.as_str()).unwrap_or(p.name);
                match param_value(&def, r, LiveId::from_str(doc_key), p.name, p.default) {
                    Some(ParamValue::Number(value)) => params.push((p.name.to_string(), value)),
                    Some(ParamValue::Bound(expr)) => {
                        let build = def.passes.iter().map(|p| &p.1).chain(def.mesh.iter()).chain(def.lines.iter()).any(|k| k.kernel().is_ok_and(|k| k.param_views().any(|q| q.name == p.name)));
                        bindings.push(ParamBinding { name: p.name.to_string(), expr, build });
                    }
                    None => {}
                }
            }
            // An input no earlier pass writes is a document text.
            for b in kernel.buffer_views().skip(1) {
                if b.access != Access::Read {
                    produced.push(b.name.to_string());
                    continue;
                }
                if produced.iter().any(|name| name == b.name) || texts.iter().any(|(n, _)| *n == b.name) {
                    continue;
                }
                let key = LiveId::from_str(b.name);
                let v = r.value(key);
                let text = if v.is_nil() {
                    def.texts.iter().find(|(n, _)| *n == b.name).map(|(_, t)| t.clone())
                } else if v.is_string_like() {
                    r.string(key)
                } else {
                    Some(r.string_list(key).join("\n"))
                };
                // Neither the document nor the kit names it: a buffer of
                // the kernels' own (a stateful pass's, swapped in later).
                let Some(text) = text else { continue };
                let codes: Vec<u32> = text.chars().take(1 << 16).map(|c| c as u32).collect();
                texts.push((b.name.to_string(), codes));
            }
        }
        let decks = r.value(live_id!(decks));
        let decks = if decks.is_nil() { def.decks } else { r.usize(live_id!(decks), def.decks).clamp(1, 2) };
        // `seed:` may be a binding too: the kernels' seed, rebuilt on a move.
        let seed_binding = match r.value(live_id!(seed)) {
            v if v.is_string_like() => match Expr::compile(&r.string(live_id!(seed)).unwrap_or_default()) {
                Ok(e) => Some(e),
                Err(e) => {
                    r.warnings.push(format!("seed: {e}"));
                    None
                }
            },
            _ => None,
        };
        let mut e = KitEngine::new(def, params, seed as u32);
        e.texts = texts;
        e.decks = decks;
        e.bindings = bindings;
        e.seed_binding = seed_binding;
        e
    }

    /// An engine on a registered kit for a host that only builds meshes
    /// (see [`headless`]): no script records.
    pub fn headless(def: Arc<KitDef>, params: &[(&str, f32)], texts: &[(&str, &str)], seed: u32) -> KitEngine {
        let mut e = KitEngine::new(def, params.iter().map(|(n, v)| (n.to_string(), *v)).collect(), seed);
        e.texts = texts.iter().map(|(n, t)| (n.to_string(), t.chars().map(|c| c as u32).collect())).collect();
        e.script = false;
        e
    }

    pub fn new(def: Arc<KitDef>, params: Vec<(String, f32)>, seed: u32) -> KitEngine {
        let decks = def.decks;
        KitEngine {
            def,
            params,
            texts: Vec::new(),
            seed,
            decks,
            built: false,
            bounds: [0.0; 6],
            out: KitFrame::default(),
            lines: Vec::new(),
            error: None,
            truncated: false,
            origin: Origin::Host,
            script: true,
            budget: UNTRUSTED_BUILD,
            left: std::cell::Cell::new(0),
            counted: std::cell::Cell::new(0),
            buffers: Default::default(),
            emitted: Default::default(),
            scratch: Default::default(),
            bindings: Vec::new(),
            seed_binding: None,
        }
    }

    fn fail(&mut self, e: String) {
        if self.error.is_none() {
            log!("vj kit {}: {e}", self.def.engine);
            self.error = Some(e);
        }
    }

    /// Per-frame work: the passes and the mesh (once, or every frame for a
    /// per-frame kernel) and the frame kernel. `true` when `mesh` was
    /// refilled.
    pub fn regen(&mut self, _dt: f32, sig: &Signals, mesh: &mut FxMesh) -> bool {
        let def = self.def.clone();
        let mut moved = false;
        for i in 0..self.bindings.len() {
            let v = self.bindings[i].expr.eval(sig);
            let was = self.params.iter().find(|(n, _)| *n == self.bindings[i].name).map(|(_, v)| *v);
            moved |= self.bindings[i].build && was != Some(v);
            let name = self.bindings[i].name.clone();
            self.set_param(&name, v);
        }
        if let Some(e) = &self.seed_binding {
            let seed = e.eval(sig).max(0.0) as u32 + 1;
            moved |= seed != self.seed;
            self.seed = seed;
        }
        // A rebuild after the first build runs on the frame budget: a
        // binding that moves every frame must not buy a build's every frame.
        let rebuild = moved && self.built;
        if rebuild {
            self.built = false;
        }
        let first = !self.built;
        if first {
            self.truncated = false;
        }
        self.counted.set(0);
        if self.origin.untrusted() || def.origin.untrusted() {
            // A stopped or refused untrusted engine runs no more kernels.
            if self.error.is_some() {
                return false;
            }
            self.budget = if first && !rebuild { UNTRUSTED_BUILD } else { UNTRUSTED_FRAME };
            self.left.set(self.budget);
        }
        let mut dirty = false;
        let mut failed = false;
        for (name, k) in &def.passes {
            if !first && !self.every_frame(k) {
                continue;
            }
            let r = self.run_pass(k, sig, first, None);
            if let Err(e) = r {
                self.fail(format!("pass `{name}`: {e}"));
                failed = true;
                break;
            }
        }
        if let Some(k) = &def.mesh {
            let per_frame = self.every_frame(k);
            if first || per_frame {
                mesh.clear();
                if failed {
                } else if let Err(e) = self.run_pass(k, sig, first, Some(&mut *mesh)) {
                    mesh.clear();
                    self.fail(e);
                }
                if per_frame {
                    mesh.pad_to_high_water();
                } else {
                    self.bounds = bounds(mesh);
                }
                dirty = true;
            }
        }
        if let Some(k) = &def.lines {
            if (first || self.every_frame(k)) && !failed {
                match self.run_pass(k, sig, first, None) {
                    Ok(()) => {
                        let n = self.emitted.get("seg").copied().unwrap_or(0);
                        let words = self.buffers.get("seg").map_or(&[][..], |v| &v[..]);
                        self.lines.clear();
                        self.lines.extend(words.iter().take(n * makepad_render_lines::layouts::SEGMENT_RECORD).map(|w| f32::from_bits(*w)));
                    }
                    Err(e) => self.fail(format!("lines: {e}")),
                }
            }
        }
        self.built = true;
        if let Some(k) = &def.frame {
            if let Err(e) = self.run_frame(k, sig) {
                self.fail(e);
            }
        }
        // A script's records are this frame's: consumed once.
        if let Some(sc) = def.script.as_ref().filter(|_| self.script) {
            self.buffers.remove(&sc.buffer);
            self.set_param(&format!("{}_count", sc.buffer), 0.0);
        }
        dirty
    }

    /// Whether the mesh is rebuilt every frame (a static mesh is exactly
    /// what it built once).
    pub fn mesh_per_frame(&self) -> bool {
        self.def.mesh.as_ref().is_some_and(|k| self.every_frame(k))
    }

    /// Hands the kernels a host buffer by name (read by any kernel that
    /// declares `name: input(..)`), e.g. records a host produced this
    /// frame; set before `regen`.
    pub fn set_input(&mut self, name: &str, words: Vec<u32>) {
        self.buffers.insert(name.to_string(), words);
        self.emitted.remove(name);
    }

    /// Sets a kernel param by name for every kernel (a host's per-frame
    /// value, e.g. the record count of a buffer it set).
    pub fn set_param(&mut self, name: &str, v: f32) {
        match self.params.iter_mut().find(|(n, _)| n == name) {
            Some(p) => p.1 = v,
            None => self.params.push((name.to_string(), v)),
        }
    }

    /// Word `i` of a kernel buffer as a float (a count a kernel keeps).
    pub fn buffer_word(&self, name: &str, i: usize) -> Option<f32> {
        self.buffers.get(name).and_then(|b| b.get(i)).map(|w| f32::from_bits(*w))
    }

    /// Whether a kernel runs every frame for this document.
    fn every_frame(&self, k: &KitKernel) -> bool {
        match (&k.per_frame_when, k.kernel()) {
            (Some(param), Ok(kernel)) => self.param_now(param, kernel).is_ok_and(|v| v.max(0.0) as usize != 0),
            (Some(_), Err(_)) => false,
            (None, _) => k.per_frame,
        }
    }

    /// Every param a kernel of this document reads (the time and seed
    /// are set apart).
    fn each_param(&self, sig: &Signals, mut set: impl FnMut(&str, f32)) {
        for (name, v) in &self.params {
            set(name, *v);
        }
        for (name, at) in SIGNALS {
            set(name, sig.0[*at]);
        }
        for (name, v) in BOUNDS.iter().zip(self.bounds) {
            set(name, v);
        }
        for (name, t) in &self.texts {
            set(&format!("{name}_len"), t.len() as f32);
        }
    }

    /// Runs `kernel` over `count` elements on the bound buffers: directly
    /// for a bundled document on a bundled kit; otherwise admitted first
    /// ([`untrusted_ledger`]: the element bound, the host-call limits, a
    /// ceiling on the worst case) and stopped once the regen's counted ops
    /// pass its budget ([`UNTRUSTED_BUILD`] / [`UNTRUSTED_FRAME`]).
    /// `true`: an element overflowed.
    fn run_kernel(&self, kernel: &KernelRef, count: usize, sig: &Signals, extra: &[(String, f32)], bound: &mut [(String, Access, Vec<u32>)]) -> Result<bool, String> {
        let pool = makepad_render_kernels::engine();
        let untrusted = self.origin.untrusted() || self.def.origin.untrusted();
        let who = || if self.def.origin.untrusted() { format!("kit `{}` (not bundled)", self.def.engine) } else { format!("{:?} document", self.origin) };
        let threads = if count == 1 { 1 } else { pool.threads() };
        let ticket = if untrusted {
            let left = self.left.get();
            if left == 0 {
                return Err(format!("{}: over its budget of {} ops", who(), self.budget));
            }
            let origin = if self.def.origin.untrusted() { self.def.origin } else { self.origin };
            let worst = makepad_script_compute_sched::admission::estimate(kernel, count).worst_ops;
            if worst > UNTRUSTED_CEILING {
                return Err(format!("{}: refused: {count} elements may run {worst} ops in the worst case; the ceiling is {UNTRUSTED_CEILING} ops", who()));
            }
            Some(untrusted_ledger().admit(kernel, count, origin, &JobBudget { work: left }).map_err(|r| format!("{}: refused: {r}", who()))?)
        } else {
            None
        };
        let mut call = kernel.call();
        self.each_param(sig, |n, v| {
            call.set_param(n, v);
        });
        for (name, v) in extra {
            call.set_param(name, *v);
        }
        call.set_time(sig.0[Signals::TIME]);
        call.set_seed(self.seed);
        if let Some(t) = &ticket {
            call.set_work_limit(t.work_limit());
            call.set_host_call_limit(t.host_call_limit());
        }
        for (name, access, v) in bound.iter_mut() {
            match access {
                Access::Read => call.input_u32(name, v),
                _ => call.output_u32(name, v),
            }
            .map_err(|e| e.to_string())?;
        }
        let stats = if count == 1 { call.run(1) } else { call.run_on_executor(count, pool.executor(), threads) };
        if let Ok(stats) = &stats {
            self.counted.set(self.counted.get().saturating_add(stats.work()));
            if ticket.is_some() {
                self.left.set(self.left.get().saturating_sub(stats.work()));
            }
        }
        match stats {
            Ok(stats) if ticket.is_some() && stats.host_error() => Err(format!("{}: a host call's input was over its limit", who())),
            Ok(stats) => Ok(stats.overflowed()),
            Err(makepad_script_compute_sched::kernel::KernelError::OverBudget { .. }) => {
                self.left.set(0);
                Err(format!("{}: stopped at its budget of {} ops", who(), self.budget))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// A param of `kernel` now: the document's value clamped to the
    /// param's range, else its default.
    fn param_now(&self, name: &str, kernel: &Kernel) -> Result<f64, String> {
        let p = kernel.param_views().find(|p| p.name == name).ok_or_else(|| format!("`{name}` is not a param of the kernel"))?;
        let v = self.params.iter().find(|(n, _)| n == name).map(|(_, v)| *v).filter(|v| v.is_finite()).unwrap_or(p.default);
        Ok(v.clamp(p.min, p.max) as f64)
    }

    /// How many records `buf` holds: an emit buffer's count, else its
    /// length at `kernel`'s stride, or a text's length.
    fn records(&self, buf: &str, kernel: &Kernel) -> usize {
        if let Some(n) = self.emitted.get(buf) {
            return *n;
        }
        let stride = kernel.buffer_views().find(|b| b.name == buf).map(|b| b.stride.max(1) as usize).unwrap_or(1);
        self.buffers.get(buf).map(|v| v.len() / stride).or_else(|| self.texts.iter().find(|(n, _)| n == buf).map(|(_, t)| t.len())).unwrap_or(0)
    }

    /// A count of `kernel` (see [`Count`]): a fn runs as a one-element
    /// kernel on the kernel's params and its buffers' records.
    fn eval_count(&self, c: &Count, kernel: &Kernel) -> Result<usize, String> {
        let total = match c {
            Count::Num(n) => *n,
            Count::Fn { program, records } => {
                let ck = program.kernel().map_err(|e| e.clone())?;
                let mut n = [0.0f32];
                let mut call = ck.call();
                for p in ck.param_views() {
                    let v = match p.name.strip_suffix("_records").filter(|b| records.iter().any(|r| r == b)) {
                        Some(buf) => self.records(buf, kernel) as f32,
                        None => self.params.iter().find(|(n, _)| *n == p.name).map(|(_, v)| *v).filter(|v| v.is_finite()).unwrap_or(p.default).clamp(p.min, p.max),
                    };
                    call.set_param(p.name, v);
                }
                call.set_seed(self.seed);
                call.output("kit_n", &mut n).map_err(|e| e.to_string())?;
                call.run(1).map_err(|e| e.to_string())?;
                drop(call);
                n[0] as f64
            }
        };
        Ok((total.max(0.0) as usize).min(1 << 22))
    }

    /// Runs one kernel over its elements, `repeat` times (or `pre_roll` on
    /// its first run), its buffers bound from and returned to the named
    /// buffers; with `mesh`, its `v` (and `ix`) records become the mesh.
    fn run_pass(&mut self, k: &KitKernel, sig: &Signals, first: bool, mut mesh: Option<&mut FxMesh>) -> Result<(), String> {
        let kernel = k.kernel().map_err(|e| e.clone())?.clone();
        let repeat = match (&k.pre_roll, first) {
            (Some(p), true) => self.eval_count(p, &kernel)?,
            _ => self.eval_count(&k.repeat, &kernel)?,
        }
        .min(4096);
        let limit = match &k.limit {
            Some(l) => Some(self.eval_count(l, &kernel)?),
            None => None,
        };
        for _ in 0..repeat {
            let count = self.eval_count(&k.count, &kernel)?;
            self.run_once(k, &kernel, count, sig, mesh.as_deref_mut())?;
            if let Some((a, b)) = &k.swap {
                if limit.is_some_and(|l| self.emitted.get(b).is_some_and(|n| *n > l)) {
                    self.truncated = true;
                    break;
                }
                let va = self.buffers.remove(a);
                let vb = self.buffers.remove(b);
                if let Some(v) = vb {
                    self.buffers.insert(a.clone(), v);
                }
                if let Some(v) = va {
                    self.buffers.insert(b.clone(), v);
                }
                let ea = self.emitted.remove(a);
                let eb = self.emitted.remove(b);
                if let Some(n) = eb {
                    self.emitted.insert(a.clone(), n);
                }
                if let Some(n) = ea {
                    self.emitted.insert(b.clone(), n);
                }
            }
        }
        Ok(())
    }

    fn run_once(&mut self, k: &KitKernel, kernel: &KernelRef, count: usize, sig: &Signals, mesh: Option<&mut FxMesh>) -> Result<(), String> {
        let is_mesh = mesh.is_some();
        if is_mesh && k.topology == Topology::Indexed && kernel.buffer_index("ix").is_none() {
            return Err("topology: @indexed needs an `ix: emit_buffer(1, n)` of local indices".to_string());
        }
        // Take every buffer the kernel names out of the map (sized), run,
        // put them back.
        let mut bound: Vec<(String, Access, Vec<u32>)> = Vec::new();
        for b in kernel.buffer_views().skip(1) {
            // Emit slots and counts are the kernel's scratch, recycled run
            // to run; every other buffer is a named one.
            let mut v = match b.access {
                Access::Emit { .. } | Access::EmitCount => self.scratch.remove(b.name),
                _ => self.buffers.remove(b.name),
            }
            .unwrap_or_default();
            match b.access {
                Access::Read => {
                    if let Some((_, t)) = self.texts.iter().find(|(n, _)| *n == b.name) {
                        v.clear();
                        v.extend_from_slice(t);
                    }
                    if v.is_empty() {
                        v.push(0);
                    }
                }
                Access::Write => {
                    let words = (count * b.stride as usize).max(1);
                    if v.len() != words {
                        v.resize(words, 0);
                    }
                }
                Access::Emit { width, capacity } => {
                    // Slots are read only up to each element's count: no
                    // need to clear them (a per-frame mesh's slots are
                    // megabytes).
                    let words = (count * width as usize * capacity as usize).max(1);
                    if v.len() != words {
                        v.resize(words, 0);
                    }
                }
                Access::EmitCount => {
                    v.clear();
                    v.resize(count.max(1), 0);
                }
            }
            bound.push((b.name.to_string(), b.access, v));
        }
        if is_mesh {
            let v = bound.iter().find(|b| b.0 == "v").ok_or("a mesh kernel emits its vertices into `v: emit_buffer(12, n)`")?;
            match v.1 {
                Access::Emit { width, .. } if width as usize == VERT_FLOATS => {}
                _ => return Err(format!("`v` is `emit_buffer({VERT_FLOATS}, n)`: pos, id, normal, aux, uv, r0, r1")),
            }
        }
        // `<input>_records`: how many records each input holds (an emit
        // buffer's count, else its length at the kernel's stride).
        let records: Vec<(String, f32)> = kernel
            .buffer_views()
            .skip(1)
            .filter(|b| b.access == Access::Read)
            .map(|b| {
                let n = self.emitted.get(b.name).copied().unwrap_or_else(|| {
                    bound.iter().find(|x| x.0 == b.name).map(|x| x.2.len() / (b.stride as usize).max(1)).unwrap_or(0)
                });
                (format!("{}_records", b.name), n as f32)
            })
            .collect();
        let overflowed = count > 0 && {
            match self.run_kernel(kernel, count, sig, &records, &mut bound) {
                Ok(overflowed) => overflowed,
                Err(e) => {
                    // The buffers go back as they were bound (a stateful
                    // pass keeps its state), no emits counted.
                    for (name, access, v) in bound {
                        match access {
                            Access::Emit { .. } | Access::EmitCount => self.scratch.insert(name, v),
                            _ => self.buffers.insert(name, v),
                        };
                    }
                    return Err(e);
                }
            }
        };
        if overflowed {
            return Err("an element emitted more records than its buffer's slots (or a loop ran past its cap)".to_string());
        }
        // Emits compact in element order; the mesh's become vertices.
        let counts_of = |bound: &[(String, Access, Vec<u32>)], name: &str| -> Vec<u32> {
            bound.iter().find(|b| b.0 == format!("{name}_count")).map(|b| b.2.clone()).unwrap_or_default()
        };
        let mut out: Vec<(String, Vec<u32>)> = Vec::new();
        if let Some(mesh) = mesh {
            let (vw, vcap, vslots) = match bound.iter().find(|b| b.0 == "v") {
                Some((_, Access::Emit { width, capacity }, v)) => (*width as usize, *capacity as usize, v),
                _ => unreachable!(),
            };
            let vcounts = counts_of(&bound, "v");
            let ix = bound.iter().find(|b| b.0 == "ix").and_then(|b| match b.1 {
                Access::Emit { width, capacity } => Some((width as usize, capacity as usize, &b.2)),
                _ => None,
            });
            let icounts = counts_of(&bound, "ix");
            for e in 0..count {
                let n = (*vcounts.get(e).unwrap_or(&0) as usize).min(vcap);
                if n == 0 {
                    continue;
                }
                let base = (mesh.verts.len() / VERT_FLOATS) as u32;
                let at = e * vcap * vw;
                mesh.verts.extend(vslots[at..at + n * vw].iter().map(|w| f32::from_bits(*w)));
                match k.topology {
                    Topology::Quads => {
                        for q in 0..(n / 4) as u32 {
                            let a = base + q * 4;
                            mesh.push_quad(a, a + 1, a + 2, a + 3);
                        }
                    }
                    Topology::Strip => {
                        for r in 1..(n / 2) as u32 {
                            let (pl, pr) = (base + (r - 1) * 2, base + (r - 1) * 2 + 1);
                            let (l, rr) = (base + r * 2, base + r * 2 + 1);
                            mesh.push_quad(pl, pr, rr, l);
                        }
                    }
                    Topology::Indexed => {
                        if let Some((iw, icap, islots)) = ix {
                            let m = (*icounts.get(e).unwrap_or(&0) as usize).min(icap) / 3 * 3;
                            let at = e * icap * iw;
                            for w in &islots[at..at + m * iw] {
                                // A float index (kernel numbers are floats
                                // unless typed int) or an int one.
                                let f = f32::from_bits(*w);
                                let local = if *w >= 0x3f80_0000 && f.is_finite() { f as u32 } else { *w };
                                mesh.idx.push(base + local.min(n as u32 - 1));
                            }
                        }
                    }
                }
            }
        }
        for (name, access, v) in bound.iter() {
            if let Access::Emit { width, capacity } = access {
                if is_mesh && (name == "v" || name == "ix") {
                    continue;
                }
                let counts = counts_of(&bound, name);
                let (w, cap) = (*width as usize, *capacity as usize);
                let mut dense = Vec::new();
                let mut n = 0;
                for e in 0..count {
                    let c = (*counts.get(e).unwrap_or(&0) as usize).min(cap);
                    let at = e * cap * w;
                    dense.extend_from_slice(&v[at..at + c * w]);
                    n += c;
                }
                self.emitted.insert(name.clone(), n);
                out.push((name.clone(), dense));
            }
        }
        for (name, access, v) in bound {
            match access {
                Access::Emit { .. } | Access::EmitCount => {
                    self.scratch.insert(name, v);
                }
                _ => {
                    // A text input goes back as it was (it is not a buffer).
                    if access == Access::Read && self.texts.iter().any(|(n, _)| *n == name) {
                        continue;
                    }
                    // An output holds what this run wrote, its records its
                    // length: a count it took in a swap with an emit buffer
                    // is the last build's (an L-system rebuilt from its
                    // axiom read the last generation's count, and grew
                    // nothing).
                    if access == Access::Write {
                        self.emitted.remove(&name);
                    }
                    self.buffers.insert(name, v);
                }
            }
        }
        for (name, v) in out {
            self.buffers.insert(name, v);
        }
        Ok(())
    }

    fn run_frame(&mut self, k: &KitKernel, sig: &Signals) -> Result<(), String> {
        let kernel = k.kernel().map_err(|e| e.clone())?.clone();
        let mut bound: Vec<(String, Access, Vec<u32>)> = Vec::new();
        for b in kernel.buffer_views().skip(1) {
            match b.access {
                Access::Write => bound.push((b.name.to_string(), b.access, vec![0; (b.stride as usize).max(1)])),
                Access::Read => bound.push((b.name.to_string(), b.access, self.buffers.get(b.name).cloned().filter(|v| !v.is_empty()).unwrap_or_else(|| vec![0]))),
                _ => return Err("the frame kernel writes outputs (one record each); it emits nothing".to_string()),
            }
        }
        self.run_kernel(&kernel, 1, sig, &[], &mut bound)?;
        let outs: Vec<(String, usize, Vec<u32>)> = kernel
            .buffer_views()
            .skip(1)
            .filter(|b| b.access == Access::Write)
            .filter_map(|b| bound.iter().position(|x| x.0 == b.name).map(|i| (b.name.to_string(), b.stride as usize, std::mem::take(&mut bound[i].2))))
            .collect();
        let v4 = |d: &[f32]| vec4(d[0], *d.get(1).unwrap_or(&0.0), *d.get(2).unwrap_or(&0.0), *d.get(3).unwrap_or(&0.0));
        let out = &mut self.out;
        out.instances.clear();
        let (mut eye, mut target, mut ft, mut fh) = (None, None, None, None);
        for (name, w, d) in outs.iter() {
            let d: Vec<f32> = d.iter().map(|x| f32::from_bits(*x)).map(|x| if x.is_finite() { x } else { 0.0 }).collect();
            match name.as_str() {
                "shape" => out.shape = v4(&d),
                "flow" => out.flow = v4(&d),
                "ext" => out.ext = v4(&d),
                "ext2" => out.ext2 = v4(&d),
                "cam_eye" => eye = Some(v4(&d)),
                "cam_target" => target = Some(v4(&d)),
                "frame_target" => ft = Some(v4(&d)),
                "frame_height" => fh = Some(d[0]),
                _ => {
                    let mut v = [0.0; 4];
                    let n = (*w).clamp(1, 4);
                    v[..n].copy_from_slice(&d[..n]);
                    out.instances.push((LiveId::from_str(name), v, n));
                }
            }
        }
        out.cam = eye.map(|e| CamPose {
            eye: vec3f(e.x, e.y, e.z),
            target: target.map(|t| vec3f(t.x, t.y, t.z)).unwrap_or(vec3f(0.0, 0.0, 0.0)),
            fov: if e.w > 1.0 { e.w.min(170.0) } else { 50.0 },
        });
        out.framing = ft.map(|t| (vec3f(t.x, t.y, t.z), t.w.max(0.05), fh.unwrap_or(0.0)));
        Ok(())
    }

    pub fn uniforms(&self) -> EngineUniforms {
        EngineUniforms { shape: self.out.shape, flow: self.out.flow }
    }

    pub fn camera(&self) -> Option<CamPose> {
        self.out.cam
    }

    pub fn framing(&self) -> Option<(Vec3f, f32, f32)> {
        self.out.framing
    }
}

fn bounds(mesh: &FxMesh) -> [f32; 6] {
    if mesh.verts.is_empty() {
        return [0.0; 6];
    }
    let mut b = [f32::MAX, f32::MAX, f32::MAX, f32::MIN, f32::MIN, f32::MIN];
    for v in mesh.verts.chunks(VERT_FLOATS) {
        for a in 0..3 {
            b[a] = b[a].min(v[a]);
            b[a + 3] = b[a + 3].max(v[a]);
        }
    }
    b
}

// ---------------------------------------------------------------------------
// The draw shader base every kit subclasses
// ---------------------------------------------------------------------------

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.draw
    use mod.geom

    mod.vjkits = {}

    // Runtime kit base: geometry, tex0 (input0/deck A), tex1 (deck B), audio helpers and a transform; kits replace hooks.
    // Default BGRA8, explicit alpha_blend true, source-over; the host draws into single-sample RGBA16F.
    // Colour clears to colors()[0] (the resolved background palette); depth clears to 1, then content backdrop, kit, lines.
    // A pixel hook must supply premultiplied RGB and coverage alpha over that colour; nonzero RGB at alpha 0 adds light.
    // Surviving mesh fragments/instances blend in submission order, depth-tested but without depth writes by default.
    // A kit may override those states: alpha_blend false replaces colour/alpha; data-format declarations always write raw.
    // A blend_op @Max override takes per-channel maxima instead of source-over; it does not use alpha as over coverage.
    // Earlier draws in this pass enter only through blending, never target reads; bound inputs/graph states are separate textures.
    // Linear-light output expects premultiplied RGB for over, straight RGB for raw/max; this host does not use MSAA coverage.
    mod.draw.DrawVjFxBase = set_type_default() do #(DrawVjFxBase::script_shader(vm)){
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.CubeVertex, geom.CubeGeom)
        tex0: texture_2d(float)
        tex1: texture_2d(float)
        has_content: uniform(0.0)

        // audio_dim  = (bins, spec_rows, spec_cursor, wave_cursor)
        // audio_meta = (tex_w, tex_h, wave_rows, hop_secs)
        // audio_env  = (bass, mid, high, rms), smoothed 0..1
        // audio_hit = (kick, snare, hat, loud) onsets 0..1; audio_drive =
        // (travel, hitpulse, lift, stereo); view_size = (aspect, w, h, 1/aspect);
        // audio_norm = auto-gained (bass, mid, high, rms); audio_form = (drop, section, 0, 0).
        // cycle = THE CYCLE: (phase 0..1, seconds into it, the period, direction).
        audio_tex: texture_2d(float)
        audio_dim: uniform(vec4(256.0, 256.0, 0.0, 0.0))
        audio_meta: uniform(vec4(256.0, 320.0, 64.0, 0.0213))
        audio_env: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        audio_hit: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        audio_drive: uniform(vec4(0.0, 0.0, 0.5, 0.0))
        view_size: uniform(vec4(1.7777, 1920.0, 1080.0, 0.5625))
        audio_norm: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        audio_form: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        cycle: uniform(vec4(0.0, 0.0, 0.0, 1.0))

        // Spectrum magnitude 0..1 at log frequency `f` (0 = 30 Hz, 1 =
        // 16 kHz), `age` 0..1 back in time (0 = now). Silence reads 0.
        audio_fft: fn(f: float, age: float) -> float {
            let rows = max(self.audio_dim.y, 1.0)
            let x = (clamp(f, 0.0, 1.0) * (self.audio_dim.x - 1.0) + 0.5) / self.audio_meta.x
            let back = clamp(age, 0.0, 1.0) * (rows - 1.0)
            let row = modf(self.audio_dim.z - back + rows * 2.0, rows)
            return self.audio_tex.sample_nearest(vec2(x, (row + 0.5) / self.audio_meta.y), 0.0).x
        }

        // Waveform sample -1..1 at `t` 0..1 (1 = the newest).
        audio_wave: fn(t: float) -> float {
            let bins = max(self.audio_dim.x, 1.0)
            let wrows = max(self.audio_meta.z, 1.0)
            let back = (1.0 - clamp(t, 0.0, 1.0)) * (bins * wrows - 1.0)
            let pos = (bins - 1.0) - back
            let ro = floor(pos / bins)
            let col = pos - ro * bins
            let row = modf(self.audio_dim.w + ro + wrows * 4.0, wrows)
            let y = (self.audio_dim.y + row + 0.5) / self.audio_meta.y
            let uv = vec2((col + 0.5) / self.audio_meta.x, y)
            return self.audio_tex.sample_nearest(uv, 0.0).x
        }

        // Stereo pair (L, R) at `t`; a mono source reads L = R.
        audio_wave2: fn(t: float) -> vec2 {
            let m = self.audio_wave(t)
            let bins = max(self.audio_dim.x, 1.0)
            let wrows = max(self.audio_meta.z, 1.0)
            let back = (1.0 - clamp(t, 0.0, 1.0)) * (bins * wrows - 1.0)
            let pos = (bins - 1.0) - back
            let ro = floor(pos / bins)
            let col = pos - ro * bins
            let row = modf(self.audio_dim.w + ro + wrows * 4.0, wrows)
            let y = (self.audio_dim.y + wrows + row + 0.5) / self.audio_meta.y
            let sd = self.audio_tex.sample_nearest(vec2((col + 0.5) / self.audio_meta.x, y), 0.0).x
            return vec2(m + sd, m - sd)
        }

        backface_culling: false
        alpha_blend: true
        depth_write: false

        v_color: varying(vec4f)

        vertex: fn() {
            let world = self.draw_list.view_transform * vec4(self.geom.geom_pos.x, self.geom.geom_pos.y, self.geom.geom_pos.z, 1.0)
            self.v_color = vec4(1.0, 1.0, 1.0, 1.0)
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * world)
            return self.vertex_pos
        }

        pixel: fn() {
            return self.v_color
        }

        fragment: fn() {
            self.fb0 = self.pixel()
        }
    }
}

/// The instance block of every kit's draw shader: the standard signal
/// block, the family's levers (`shape`, `flow`, `ext`, `ext2`: the frame
/// kernel's), and `rm` = (viewport aspect, host zoom, 0, 0). A kit's other
/// instances (`name: instance(..)`) are set by name from the frame kernel.
#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawVjFxBase {
    #[deref]
    pub draw_vars: DrawVars,
    /// (time, beat position, beat phase 0..1, eased pulse).
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub time_beat: Vec4f,
    /// (bar phase 0..1, bpm, audio energy 0..1, dt).
    #[live(vec4(0.0, 120.0, 0.0, 0.0))]
    pub sig: Vec4f,
    /// p0..p3.
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub user: Vec4f,
    /// p4..p7.
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub user_b: Vec4f,
    /// p8..p11.
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub user_c: Vec4f,
    /// (sway, sway_freq, growth 0..1, twist).
    #[live(vec4(0.0, 1.0, 1.0, 0.0))]
    pub anim: Vec4f,
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub shape: Vec4f,
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub flow: Vec4f,
    #[live(vec4(0.28, 0.94, 1.0, 1.0))]
    pub col_a: Vec4f,
    #[live(vec4(1.0, 0.25, 0.63, 1.0))]
    pub col_b: Vec4f,
    #[live(vec4(1.0, 1.0, 1.0, 1.0))]
    pub col_c: Vec4f,
    #[live(vec4(0.01, 0.012, 0.03, 1.0))]
    pub col_bg: Vec4f,
    /// (fog density, emissive gain, content mix, unused).
    #[live(vec4(0.05, 1.0, 0.0, 0.0))]
    pub fog: Vec4f,
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub ext: Vec4f,
    #[live(vec4(0.0, 0.0, 0.0, 0.0))]
    pub ext2: Vec4f,
    /// (viewport aspect, host zoom (1 = stock), unused, unused).
    #[live(vec4(1.7777, 1.0, 0.0, 0.0))]
    pub rm: Vec4f,
}

impl DrawVjFxBase {
    /// The frame kernel's levers onto the instance block (before the draw
    /// adds its instance).
    pub fn set_kit_frame(&mut self, cx: &Cx, out: &KitFrame) {
        self.ext = out.ext;
        self.ext2 = out.ext2;
        for (id, v, n) in &out.instances {
            self.draw_vars.set_dyn_instance(cx, *id, &v[..*n]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernels of a kit text (evaluated in a VM with the fx shaders),
    /// by field name.
    fn kit(text: &str) -> Result<KitDef, String> {
        let mut cx = super::super::doc::test_cx();
        cx.with_vm(|vm| parse_kit(vm, "t", &format!("{{ engine: \"t\" shader: \"DrawVjFxBase\"\n{text}\n}}"), "kits/t.splash"))
    }

    fn kernel(text: &str) -> KitKernel {
        let mut d = kit(text).unwrap_or_else(|e| panic!("{e}"));
        d.mesh.take().or(d.frame.take()).or(d.lines.take()).or_else(|| d.passes.pop().map(|p| p.1)).expect("a kernel")
    }

    fn sig() -> Signals {
        Signals([0.0; super::super::expr::SIG_COUNT])
    }

    fn def(mesh: Option<KitKernel>, frame: Option<KitKernel>) -> Arc<KitDef> {
        Arc::new(KitDef { engine: "t".into(), static_name: "t", aliases: vec![], shader: live_id!(DrawVjFxBase), dials: vec![], backdrop: 0.0, decks: 1, fullscreen: false, front: false, enums: vec![], keys: vec![], passes: vec![], mesh, frame, lines: None, line_style: Default::default(), texts: vec![], binds: vec![], sims: false, script: None, origin: Origin::Host, file: "t".into() })
    }

    #[test]
    fn a_kernel_object_becomes_a_kernel() {
        let k = kernel(" mesh: Kernel{\n  count: 10\n  topology: @strip\n  n: param(3, 1, 8)\n  v: emit_buffer(12, 4)\n  lift: fn(x) { return x * n }\n  element: fn(i) {\n   emit(v, vec3(lift(1.0)), 0.0, vec3(0.0), 0.0, vec2(0.0), 0.0, 0.0)\n  }\n }");
        assert!(matches!(k.count, Count::Num(n) if n == 10.0));
        assert_eq!(k.topology, Topology::Strip);
        assert!(!k.per_frame);
        // `lift` is compiled in (the entry reaches it); `n` is the declared param.
        let compiled = k.kernel().expect("compiles");
        assert!(compiled.param_views().any(|p| p.name == "n" && p.default == 3.0 && p.min == 1.0 && p.max == 8.0));
        // A signal read without a declaration is a param the host sets, and
        // makes the kernel run every frame.
        let k = kernel(" mesh: Kernel{\n  v: emit_buffer(12, 4)\n  element: fn(i) {\n   let beat_x = beat * 2.0\n   emit(v, vec3(beat_x), 0.0, vec3(0.0), 0.0, vec2(0.0), 0.0, 0.0)\n  }\n }");
        assert!(k.per_frame);
        assert!(k.kernel().expect("compiles").param_views().any(|p| p.name == "beat"));
        // Counts: fns of params and records.
        let src = " a: Kernel{\n  count: fn() { n * 2 + 1 }\n  n: param(3, 1, 8)\n  out: output(f32)\n  element: fn(i) { out[i] = float(i) }\n }\n mesh: Kernel{\n  count: fn() { out_records }\n  out: input(f32)\n  v: emit_buffer(12, 4)\n  element: fn(i) { emit(v, vec3(out[i]), 0.0, vec3(0.0), 0.0, vec2(0.0), 0.0, 0.0) }\n }";
        let mut e = KitEngine::new(Arc::new(kit(src).unwrap()), vec![("n".into(), 4.0)], 1);
        let mut mesh = FxMesh::default();
        e.regen(0.0, &sig(), &mut mesh);
        assert!(e.error.is_none(), "{:?}", e.error);
        assert_eq!(mesh.vertex_count(), 9, "a: 4 * 2 + 1 elements, the mesh one per record");
    }

    #[test]
    fn quads_and_strips_become_indexed_triangles() {
        let src = " mesh: Kernel{\n count: 3\n topology: @quads\n v: emit_buffer(12, 8)\n element: fn(i) {\n  for k in 0..4 { emit(v, vec3(float(k), float(i), 0.0), float(i), vec3(0.0, 0.0, 1.0), 0.0, vec2(0.0), 0.0, 0.0) }\n  if i == 1 { for k in 0..4 { emit(v, vec3(float(k), 9.0, 0.0), 1.0, vec3(0.0), 0.0, vec2(0.0), 0.0, 0.0) } }\n }\n}";
        let mut e = KitEngine::new(def(Some(kernel(src)), None), vec![], 1);
        let mut mesh = FxMesh::default();
        assert!(e.regen(0.0, &sig(), &mut mesh));
        assert!(e.error.is_none(), "{:?}", e.error);
        assert_eq!(mesh.vertex_count(), 16);
        assert_eq!(mesh.idx.len(), 4 * 6);
        assert_eq!(&mesh.idx[6..12], &[4, 5, 6, 4, 6, 7]);
        // The second element's second quad is its own (y = 9).
        assert_eq!(mesh.verts[8 * VERT_FLOATS + 1], 9.0);
        assert!(!e.regen(0.0, &sig(), &mut mesh), "a static mesh builds once");
    }

    #[test]
    fn the_frame_kernel_sets_levers_camera_and_named_instances() {
        let src = " frame: Kernel{\n area: param(8.0, 2.0, 60.0)\n shape: output(vec4)\n tile: output(vec4)\n cam_eye: output(vec4)\n cam_target: output(vec4)\n element: fn(i) {\n  shape[0] = vec4(area, beat, 0.0, 1.0)\n  tile[0] = vec4(2.0)\n  cam_eye[0] = vec4(0.0, 1.0, 5.0, 40.0)\n  cam_target[0] = vec4(0.0)\n }\n}";
        let mut e = KitEngine::new(def(None, Some(kernel(src))), vec![("area".into(), 100.0)], 1);
        let mut s = sig();
        s.0[Signals::BEAT] = 3.0;
        e.regen(0.0, &s, &mut FxMesh::default());
        assert!(e.error.is_none(), "{:?}", e.error);
        assert_eq!(e.out.shape, vec4(60.0, 3.0, 0.0, 1.0), "the key clamps to the param's range; the signal is set");
        assert_eq!(e.out.instances, vec![(live_id!(tile), [2.0, 2.0, 2.0, 2.0], 4)]);
        let cam = e.camera().unwrap();
        assert_eq!((cam.eye.z, cam.fov), (5.0, 40.0));
    }

    #[test]
    fn a_kernel_error_names_the_kit_line() {
        let k = kernel(" mesh: Kernel{\n  v: emit_buffer(12, 4)\n  element: fn(i) {\n   emit(v, nope)\n  }\n }");
        let err = k.kernel().unwrap_err().clone();
        // Kit line 1 is the test's `{ engine .. shader ..` line.
        assert!(err.contains("/t/") && err.contains(":5:"), "{err}");
    }

    /// A document that is not bundled (the store, an AI, a peer,
    /// livecode), or a kit that is not, runs its kernels admitted and under
    /// a counted budget: a worst case past the ceiling is refused before
    /// anything runs, a job that runs past the budget is stopped by its
    /// count (not a frozen host, and the same on every machine) and the
    /// engine stops there, and a fair job gives what the trusted path gives.
    #[test]
    fn an_untrusted_document_s_hostile_kernel_is_refused_or_cancelled_and_a_fair_one_runs() {
        let heavy = || kernel(" mesh: Kernel{\n  count: fn() { n }\n  n: param(16, 1, 4000000)\n  v: emit_buffer(12, 4)\n  element: fn(i) {\n   let a = 0.0\n   for k in 0..20000 {\n    a = a + sin(float(k) * 0.001 + float(i))\n   }\n   emit(v, vec3(a), 0.0, vec3(0.0), 0.0, vec2(0.0), 0.0, 0.0)\n  }\n }");
        let untrusted = [(Origin::Store, Origin::Host), (Origin::Ai, Origin::Host), (Origin::Lan, Origin::Host), (Origin::Livecode, Origin::Host), (Origin::Host, Origin::Livecode)];
        let engine = |n: Option<f32>, doc: Origin, code: Origin| {
            let mut d = def(Some(heavy()), None);
            Arc::get_mut(&mut d).unwrap().origin = code;
            let mut e = KitEngine::new(d, n.map(|n| vec![("n".into(), n)]).unwrap_or_default(), 1);
            e.origin = doc;
            e
        };
        // The element's worst case in counted ops: what the counts below
        // are measured in (the same on every machine).
        let per = makepad_script_compute::cost::element_ops(heavy().kernel().unwrap());
        let refused = (UNTRUSTED_CEILING / per + 1) as f32;
        assert!(refused <= 4_000_000.0, "the param reaches past the ceiling ({per} ops an element)");
        for (doc, code) in untrusted {
            // Past the ceiling: refused before anything runs.
            let mut e = engine(Some(refused), doc, code);
            let mut mesh = FxMesh::default();
            e.regen(0.0, &sig(), &mut mesh);
            let err = e.error.clone().unwrap_or_else(|| panic!("{doc:?}/{code:?}: the job ran"));
            assert!(err.contains("refused") && err.contains("worst case"), "{err}");
            assert_eq!(mesh.vertex_count(), 0);
        }
        // Ten build budgets of elements: admitted (a worst case under the
        // ceiling), stopped by its count at the build budget, and the
        // engine runs nothing after. The same stop, word for word, twice.
        let over = (UNTRUSTED_BUILD / per * 10) as f32;
        assert!(over <= 4_000_000.0 && over as u64 * per < UNTRUSTED_CEILING);
        let stop = || {
            let mut e = engine(Some(over), Origin::Ai, Origin::Host);
            let mut mesh = FxMesh::default();
            e.regen(0.0, &sig(), &mut mesh);
            let err = e.error.clone().expect("stopped");
            assert_eq!(e.left.get(), 0, "the budget is spent");
            e.regen(1.0 / 60.0, &sig(), &mut mesh);
            assert_eq!(e.error.as_ref(), Some(&err), "a stopped engine runs no more kernels");
            err
        };
        let err = stop();
        assert_eq!(err, format!("Ai document: stopped at its budget of {UNTRUSTED_BUILD} ops"));
        assert_eq!(stop(), err);
        // At its default count each untrusted engine runs.
        let mut mesh = FxMesh::default();
        for (doc, code) in untrusted {
            let mut e = engine(None, doc, code);
            e.regen(0.0, &sig(), &mut mesh);
            assert!(e.error.is_none(), "{doc:?}/{code:?}: {:?}", e.error);
            assert_eq!(mesh.vertex_count(), 16);
        }
        // A fair kernel runs untrusted as it does trusted (per frame too).
        let fair = || kernel(" mesh: Kernel{\n  count: 500\n  per_frame: true\n  topology: @quads\n  v: emit_buffer(12, 4)\n  element: fn(i) {\n   let x = float(i) + time\n   for c in 0..4 {\n    emit(v, vec3(x, float(c), rand01(seed, i, c)), 0.0, vec3(0.0), 0.0, vec2(0.0), 0.0, 0.0)\n   }\n  }\n }");
        let run = |doc: Origin, code: Origin| {
            let mut d = def(Some(fair()), None);
            Arc::get_mut(&mut d).unwrap().origin = code;
            let mut e = KitEngine::new(d, vec![], 3);
            e.origin = doc;
            let mut mesh = FxMesh::default();
            e.regen(0.0, &sig(), &mut mesh);
            let mut s = sig();
            s.0[Signals::TIME] = 0.5;
            e.regen(1.0 / 60.0, &s, &mut mesh);
            assert!(e.error.is_none(), "{doc:?}: {:?}", e.error);
            mesh.verts
        };
        let trusted = run(Origin::Host, Origin::Host);
        assert_eq!(trusted.len(), 500 * 4 * VERT_FLOATS);
        assert_eq!(run(Origin::Store, Origin::Host), trusted);
        assert_eq!(run(Origin::Ai, Origin::Livecode), trusted);
    }

    /// Only a bundled document's exact text is trusted: an edited copy, or
    /// any other text claiming to be the host's, is not.
    #[test]
    fn only_bundled_document_text_runs_trusted() {
        let mut cx = super::super::doc::test_cx();
        cx.with_vm(super::super::script_mod);
        let (stem, source) = crate::effects::seed::bundled_presets()
            .iter()
            .find(|(_, s)| s.lines().any(|l| l.trim() == "engine: \"firefly\""))
            .expect("a bundled firefly document");
        let parse = |cx: &mut Cx, text: &str, origin: Origin| {
            let doc = cx.with_vm(|vm| super::super::doc::EffectDoc::parse_from(vm, stem, text, origin)).unwrap();
            let super::super::engines::Engine::Kit(e) = &doc.engine else { panic!("a kit engine") };
            assert_eq!(e.origin, doc.origin);
            doc.origin
        };
        assert_eq!(parse(&mut cx, source, Origin::Store), Origin::Host);
        let edited = source.replacen("engine:", "// edited\n    engine:", 1);
        assert_eq!(parse(&mut cx, &edited, Origin::Host), Origin::Store);
        assert_eq!(parse(&mut cx, &edited, Origin::Ai), Origin::Ai);
        assert_eq!(parse(&mut cx, &edited, Origin::Livecode), Origin::Livecode);
        let plain = cx.with_vm(|vm| super::super::doc::EffectDoc::parse(vm, stem, &edited)).unwrap();
        assert_eq!(plain.origin, Origin::Store);
    }

    fn engine_with_texts(def: Arc<KitDef>, params: Vec<(String, f32)>) -> KitEngine {
        let texts = def.texts.iter().map(|(n, t)| (n.clone(), t.chars().map(|c| c as u32).collect())).collect();
        let mut e = KitEngine::new(def, params, 7);
        e.texts = texts;
        e
    }

    /// The L-system kernels grow the plant the Rust turtle grew (lsys.rs,
    /// deleted; its numbers for this program recorded here): 422 segments,
    /// a tube of `sides` quads each.
    #[test]
    fn the_lsystem_kit_grows_the_classic_plant() {
        let text = include_str!("../../../../resources/effects/kits/lsystem.splash");
        let mut cx = super::super::doc::test_cx();
        let mut def = cx.with_vm(|vm| parse_kit(vm, "lsystem", text, "lsystem")).unwrap();
        def.texts = vec![("axiom".into(), "X".into()), ("rules".into(), "X=F[+X][-X]FX\nF=FF".into())];
        let def = Arc::new(def);
        let mut e = engine_with_texts(def.clone(), vec![("iterations".into(), 5.0), ("sides".into(), 5.0), ("bloom".into(), 0.0)]);
        let mut mesh = FxMesh::default();
        e.regen(0.0, &sig(), &mut mesh);
        assert!(e.error.is_none(), "{:?}", e.error);
        // With blossoms: one octahedron per branch end (every `]`).
        let mut blooming = engine_with_texts(def.clone(), vec![("iterations".into(), 5.0), ("sides".into(), 5.0)]);
        let mut with_buds = FxMesh::default();
        blooming.regen(0.0, &sig(), &mut with_buds);
        assert_eq!(with_buds.vertex_count(), mesh.vertex_count() + 242 * 6);
        let segments = 422;
        assert_eq!(mesh.vertex_count(), segments * 10);
        assert_eq!(mesh.idx.len(), segments * 30);
        let top = mesh.verts.chunks(VERT_FLOATS).map(|v| v[1]).fold(0.0f32, f32::max);
        assert!(top > 5.0 && top < 12.0, "reach {top}");
        // A dial that moves a bound param rebuilds the plant from the axiom:
        // every segment again, at the new angle.
        let mut turning = engine_with_texts(def, vec![("iterations".into(), 5.0), ("sides".into(), 5.0), ("bloom".into(), 0.0)]);
        turning.bindings.push(ParamBinding { name: "angle".into(), expr: Expr::compile("25.7 + 10.0*p0").unwrap(), build: true });
        let mut turned = FxMesh::default();
        turning.regen(0.0, &sig(), &mut turned);
        assert_eq!(turned.verts, mesh.verts, "the bound angle at rest is the classic plant");
        let mut moved = sig();
        moved.0[Signals::P0] = 1.0;
        assert!(turning.regen(0.0, &moved, &mut turned), "a moved angle rebuilds the plant");
        assert!(turning.error.is_none() && !turning.truncated, "the rebuild derives from the axiom: {:?}", turning.error);
        assert_eq!(turned.vertex_count(), segments * 10, "the rebuild grows every segment");
        assert_ne!(turned.verts, mesh.verts, "the rebuilt plant turns to the new angle");
    }

    /// Every bundled document of a kit family parses without warnings, and builds geometry
    /// and its levers without a kernel error.
    #[test]
    fn every_kit_document_loads_and_builds() {
        kit_documents_build(false);
    }

    /// The same documents edited by a byte (so not bundled text: from the
    /// store, an AI, a peer): admitted as untrusted (the same admission a
    /// kit an AI forked gets), they build and run their frames within the
    /// untrusted budgets.
    #[test]
    fn every_kit_document_builds_as_an_untrusted_copy() {
        kit_documents_build(true);
    }

    fn kit_documents_build(untrusted: bool) {
        let mut cx = super::super::doc::test_cx();
        cx.with_vm(super::super::script_mod);
        let only = std::env::var("VJ_KIT_DOCS").ok();
        let mut failed = Vec::new();
        let mut built = 0;
        for (stem, source) in crate::effects::seed::bundled_presets() {
            if only.as_ref().is_some_and(|o| !o.split(',').any(|x| stem.contains(x.trim()))) {
                continue;
            }
            let Some(engine) = source.lines().find_map(|l| l.trim().strip_prefix("engine:").map(|e| e.trim().trim_matches('"').to_string())) else { continue };
            if find(&engine).is_none() {
                continue;
            }
            let source = if untrusted { format!("{source}\n// edited\n") } else { source.to_string() };
            let doc = match cx.with_vm(|vm| super::super::doc::EffectDoc::parse_from(vm, stem, &source, Origin::Ai)) {
                Ok(doc) => doc,
                Err(e) => {
                    failed.push(format!("{stem}: {e}"));
                    continue;
                }
            };
            let want = if untrusted { Origin::Ai } else { Origin::Host };
            if doc.origin != want {
                failed.push(format!("{stem}: origin {:?}, not {want:?}", doc.origin));
            }
            let super::super::engines::Engine::Kit(mut e) = doc.engine else {
                failed.push(format!("{stem}: not a kit engine"));
                continue;
            };
            let warnings: Vec<_> = doc.warnings.iter().filter(|w| w.contains("kit") || w.contains("unknown")).collect();
            let mut mesh = FxMesh::default();
            let t0 = std::time::Instant::now();
            e.regen(0.0, &sig(), &mut mesh);
            let build = t0.elapsed();
            let build_ops = e.counted.get();
            let t1 = std::time::Instant::now();
            let mut frame_ops = 0u64;
            for f in 1..=10 {
                let mut s = sig();
                s.0[Signals::TIME] = f as f32 / 60.0;
                e.regen(1.0 / 60.0, &s, &mut mesh);
                frame_ops = frame_ops.max(e.counted.get());
            }
            let frame = t1.elapsed() / 10;
            if let Some(err) = &e.error {
                failed.push(format!("{stem}: {err}"));
            } else if !warnings.is_empty() {
                failed.push(format!("{stem}: {warnings:?}"));
            } else if mesh.vertex_count() == 0 && e.def.mesh.is_some() && e.def.script.is_none() {
                // (A kit drawing what a script spawns starts empty.)
                failed.push(format!("{stem}: no geometry"));
            }
            eprintln!("kit doc {stem} ({engine}): {} verts, build {build:?} {build_ops} ops, frame {frame:?} {frame_ops} ops", mesh.vertex_count());
            built += 1;
        }
        assert!(failed.is_empty(), "{failed:#?}");
        eprintln!("{built} kit documents");
    }

    /// Every kit file of the checkout, bundled or in progress, and every
    /// bundled kit: they evaluate and every kernel (and count) compiles.
    #[test]
    fn every_kit_evaluates_and_its_kernels_compile() {
        let mut cx = super::super::doc::test_cx();
        let mut texts: Vec<(String, String)> = BUNDLED.iter().map(|(e, t)| (e.to_string(), t.to_string())).collect();
        if let Some(dir) = kit_dir() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let stem = path.file_stem().unwrap().to_string_lossy().to_string();
                if path.extension().and_then(|e| e.to_str()) == Some("splash") && stem != "vj_std" {
                    texts.push((stem, std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut failed = Vec::new();
        for (engine, text) in texts {
            match cx.with_vm(|vm| parse_kit(vm, &engine, &text, &engine)) {
                Err(e) => failed.push(format!("{engine}: {e}")),
                Ok(def) => {
                    for k in def.kernels() {
                        for p in k.programs() {
                            if let Err(e) = p.kernel() {
                                failed.push(format!("{engine}: {e}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
