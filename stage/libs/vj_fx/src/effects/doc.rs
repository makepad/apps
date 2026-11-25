//! Effect-document evaluation: a `.splash` source in, an [`EffectDoc`] out.
//!
//! The document is a makepad-script source whose LAST EXPRESSION is one flat
//! object (see the module docs in `mod.rs` for the full key reference — that
//! reference is the contract an LLM authors against). Evaluation happens at
//! LOAD time; the only per-frame script pieces are the compiled binding
//! expressions (`expr.rs`, nanoseconds) and — for the emitters engine — the
//! document's bounded `frame:` tick function (hosted like a game tick).
//!
//! Reading is forgiving by design: a missing key is a default, a wrong-typed
//! key is a default plus a warning collected on the doc (surfaced in the
//! widget status), and unknown keys are ignored. An AI-authored document
//! should degrade, not vanish.

use super::engines::*;
use super::expr::{Animatable, Expr, USER_SLOTS};
use super::text_feed::{self, TextCase, TextPickMode, TextRequest};
use makepad_widgets::makepad_script::numeric::{NumericValue, NumericValueTag};
use makepad_widgets::makepad_script::EvalLimits;
pub use makepad_script_compute_sched::admission::Origin;
use makepad_widgets::*;

/// Prepended to every document before evaluation: std + the pod type names
/// (`float`, `vec2`… live in `mod.pod`) + math + the shader io helpers + the
/// shared stdlib (`mod.shared`, on the last line so line numbers stay), so
/// `shader:` hook functions can carry type annotations and use `instance`/
/// `uniform` the way widget shaders do.
const DOC_PRELUDE: &str =
    "use mod.std.*\nuse mod.pod.*\nuse mod.math.*\nuse mod.shader.*\nuse mod.draw use mod.shared.* use mod.vjlib.*\nuse mod.vjpost_types.*\n";

/// The documents' shared helpers ([`VJLIB`]), registered once per VM as
/// `mod.vjlib`: every top-level `fn` of the file, exported by its name.
pub const VJLIB: &str = include_str!("vj_lib.splash");

pub(crate) fn register_vjlib(vm: &mut ScriptVm) {
    let modules = vm.modules();
    if vm.heap().value(modules, live_id!(vjlib).into(), NoTrap).as_object().is_some() {
        return;
    }
    let exports: String = VJLIB.lines().filter_map(|l| l.strip_prefix("fn ").and_then(|r| r.split('(').next())).map(|n| format!("{0}: {0} ", n.trim())).collect();
    vm.capture_errors();
    let value = vm.eval(ScriptMod::new("", "", "vjfx://vjlib", 0, 0, &format!("use mod.math.*\nuse mod.pod.*\n{VJLIB}\n{{{exports}}}\n"), &[]));
    let errors = vm.take_errors();
    if !errors.is_empty() {
        log!("vj lib: {}", errors.join("; "));
    }
    if value.as_object().is_some() {
        vm.heap_mut().set_value(modules, live_id!(vjlib).into(), value, NoTrap);
    }
}

// ---------------------------------------------------------------------------
// Small forgiving readers (trimmed from the sandbox's value helpers).
// ---------------------------------------------------------------------------

pub(crate) struct Reader<'a, 'v> {
    pub vm: &'a mut ScriptVm<'v>,
    pub obj: ScriptObject,
    pub warnings: Vec<String>,
}

impl<'a, 'v> Reader<'a, 'v> {
    pub fn value(&mut self, key: LiveId) -> ScriptValue {
        let v = self.vm.heap().value(self.obj, key.into(), NoTrap);
        if v.is_err() {
            NIL
        } else {
            v
        }
    }

    pub fn f32(&mut self, key: LiveId, default: f32) -> f32 {
        let v = self.value(key);
        if v.is_nil() {
            return default;
        }
        let numeric = NumericValue::from_script_value_heap(self.vm.heap(), v, Default::default());
        match numeric.kind() {
            NumericValueTag::F64 => { let f = numeric.as_f64().unwrap(); f as f32 },
            _ => {
                self.warnings.push(format!("{key}: expected a number"));
                default
            }
        }
    }

    pub fn usize(&mut self, key: LiveId, default: usize) -> usize {
        self.f32(key, default as f32).max(0.0) as usize
    }

    pub fn string(&mut self, key: LiveId) -> Option<String> {
        let v = self.value(key);
        if v.is_nil() {
            return None;
        }
        self.vm.heap_mut().cast_to_owned_string(v, "vjfx doc string")
    }

    /// A number OR a binding-expression string (the animatable contract).
    pub fn anim(&mut self, key: LiveId, default: f32) -> Animatable {
        let v = self.value(key);
        if v.is_nil() {
            return Animatable::Const(default);
        }
        // is_string_like, NOT as_string: short literals ("p0", "bar",
        // "pulse") are INLINE strings — a different type tag that
        // as_string() misses, which silently turned bare-signal bindings
        // into numeric garbage.
        if v.is_string_like() {
            let src = self
                .vm.heap_mut()
                .cast_to_owned_string(v, "vjfx binding")
                .unwrap_or_default();
            return match Expr::compile(&src) {
                Ok(e) => Animatable::Bound(e),
                Err(err) => {
                    self.warnings.push(format!("{key}: bad binding — {err}"));
                    Animatable::Const(default)
                }
            };
        }
        let numeric = NumericValue::from_script_value_heap(self.vm.heap(), v, Default::default());
        match numeric.kind() {
            NumericValueTag::F64 => { let f = numeric.as_f64().unwrap(); Animatable::Const(f as f32) },
            _ => {
                self.warnings
                    .push(format!("{key}: expected a number or a binding string"));
                Animatable::Const(default)
            }
        }
    }

    pub fn color(&mut self, key: LiveId, default: Vec4f) -> Vec4f {
        self.written_color(key).unwrap_or(default)
    }

    /// The colour the document wrote for `key`; `None` where the default
    /// stands instead (the key left out, or not a colour, which warns).
    /// For a caller that must know whether the author chose the colour.
    pub fn written_color(&mut self, key: LiveId) -> Option<Vec4f> {
        let v = self.value(key);
        if v.is_nil() {
            return None;
        }
        let numeric = NumericValue::from_script_value_heap(self.vm.heap(), v, Default::default());
        match numeric.kind() {
            NumericValueTag::Color => { let c = numeric.as_color().unwrap(); Some(c) },
            NumericValueTag::Vec4 => { let c = numeric.as_vec4().unwrap(); Some(c) },
            _ => {
                self.warnings
                    .push(format!("{key}: expected a color literal like #x40f0ff"));
                None
            }
        }
    }

    pub fn vec3(&mut self, key: LiveId, default: Vec3f) -> Vec3f {
        let v = self.value(key);
        if v.is_nil() {
            return default;
        }
        let numeric = NumericValue::from_script_value_heap(self.vm.heap(), v, Default::default());
        match numeric.kind() {
            NumericValueTag::Vec3 => { let p = numeric.as_vec3().unwrap(); p },
            _ => {
                self.warnings.push(format!("{key}: expected vec3(x, y, z)"));
                default
            }
        }
    }

    fn list_len(&self, v: ScriptValue) -> usize {
        if let Some(a) = v.as_array() {
            self.vm.heap().array_len(a)
        } else if let Some(o) = v.as_object() {
            self.vm.heap().vec_len(o)
        } else {
            0
        }
    }

    fn list_item(&self, v: ScriptValue, index: usize) -> ScriptValue {
        if let Some(a) = v.as_array() {
            self.vm.heap().array_index(a, index, NoTrap)
        } else if let Some(o) = v.as_object() {
            self.vm.heap().vec_value(o, index, NoTrap)
        } else {
            NIL
        }
    }

    pub fn string_list(&mut self, key: LiveId) -> Vec<String> {
        let v = self.value(key);
        let len = self.list_len(v);
        let mut out = Vec::with_capacity(len);
        for index in 0..len {
            let item = self.list_item(v, index);
            if let Some(s) = self.vm.heap_mut().cast_to_owned_string(item, "vjfx doc list") {
                out.push(s);
            }
        }
        out
    }

    /// The dials of the list at `key`, in list order — see [`DialDecl`]. The
    /// short form leaves out what its place says: `["SYNC", {name: "SOFT"
    /// default: 0.15}, nil, "DRIVE"]` (an entry without `bind` drives the
    /// slot of its place, [`slot_for_place`]; a name alone rests at
    /// mid-knob; `nil` skips a place). Forgiving: a bad entry, one bound to
    /// the host's lever and every dial past [`MAX_DIALS`] warn and are
    /// skipped. A document and a kit read their dials here.
    pub(crate) fn dials(&mut self, key: LiveId) -> Vec<DialDecl> {
        let list = self.value(key);
        let mut dials = Vec::new();
        for place in 0..self.list_len(list) {
            let entry = self.list_item(list, place);
            if entry.is_nil() {
                continue;
            }
            if dials.len() >= MAX_DIALS {
                self.warnings.push(format!("more than {MAX_DIALS} dials — extras dropped"));
                break;
            }
            let (label, bind, default) = if entry.is_string_like() {
                (self.vm.heap_mut().cast_to_owned_string(entry, "vjfx dial").unwrap_or_default(), None, 0.5)
            } else if let Some(obj) = entry.as_object() {
                let outer = self.obj;
                self.obj = obj;
                let label = self.string(live_id!(name)).unwrap_or_default();
                let bind = self.string(live_id!(bind));
                let default = self.f32(live_id!(default), 0.5).clamp(0.0, 1.0);
                self.obj = outer;
                (label, bind, default)
            } else {
                (String::new(), None, 0.5)
            };
            let index = match bind.as_deref() {
                None => Some(slot_for_place(place)).filter(|slot| *slot < DOC_SLOTS),
                Some(bind) => slot_for_bind(bind),
            };
            match index {
                Some(index) if !label.is_empty() => dials.push(DialDecl { label, index, default }),
                _ if bind.as_deref().and_then(bind_number) == Some(HOST_LEVER) => self.warnings.push(format!(
                    "dials: \"{label}\" binds p{HOST_LEVER}, the host's lever (the mix or the amount) — skipped"
                )),
                _ => self.warnings.push(
                    "dials: each entry is {name: \"…\", bind: \"p0\"..\"p2\" or \"p4\"..\"p11\", default: 0.5}, or \"NAME\" in its param's place — skipped"
                        .to_string(),
                ),
            }
        }
        dials
    }
}


// ---------------------------------------------------------------------------
// Growth animation of the l-system (and anything using u_growth).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum GrowMode {
    Off,
    Loop,
    PingPong,
}

// ---------------------------------------------------------------------------
// The parsed document.
// ---------------------------------------------------------------------------

pub struct CamCfg {
    /// None = auto-framed from the mesh bounds / engine defaults.
    pub dist: Option<f32>,
    pub height: Option<f32>,
    /// Radians/sec orbit around the subject.
    pub orbit: f32,
    pub fov: f32,
    /// BINDABLE CAMERA: a key given as a binding string animates per frame
    /// (the constant above then holds its resting default). `orbit`, when
    /// bound, is a RATE that is integrated (no yaw jumps).
    pub dist_anim: Option<Animatable>,
    pub height_anim: Option<Animatable>,
    pub orbit_anim: Option<Animatable>,
    pub fov_anim: Option<Animatable>,
    /// `cam_cut`: a rising edge above 0.5 re-seeds the camera angle (a
    /// phrase cut), e.g. `cam_cut: "step(0.97, bar) * kick"`.
    pub cut: Option<Animatable>,
}

/// The fewest dials a finished document declares (the library's rule for
/// its documents; the readers take fewer).
pub const MIN_DIALS: usize = 4;
/// The most dials a document or kit declares; the readers drop the rest.
pub const MAX_DIALS: usize = 10;
/// The most dials a kinetic kit declares (and so a document on the
/// kinetic engine, which takes its kit's list): p0..p2 and p4..p16.
pub const KIT_MAX_DIALS: usize = 16;
/// The slots a document's own `dials:` list may bind: p0..p11, the ones
/// its shaders read (`self.user`, `self.user_b`, `self.user_c`). Only a
/// kinetic kit's dials go further, to p16 (kinetic_host.rs).
pub const DOC_SLOTS: usize = 12;
/// The user slot the HOST drives (p3, `self.user.w`): a transition's mix,
/// a layer's opacity, an adjustment's amount. No dial binds it.
pub const HOST_LEVER: usize = 3;

/// The slot a dial without `bind` drives: the slot of its place in the
/// list, skipping the host's lever (places 0, 1, 2, 3, 4 … drive p0, p1,
/// p2, p4, p5 …). In a document's own list a place past p11 has no slot
/// (`>= DOC_SLOTS`).
pub fn slot_for_place(place: usize) -> usize {
    if place < HOST_LEVER { place } else { place + 1 }
}

/// The slot `bind: "pN"` names, read as the binding signals read `pN`;
/// `None` for the host's lever, a slot past p11 or anything else.
pub(crate) fn slot_for_bind(bind: &str) -> Option<usize> {
    bind_number(bind).filter(|slot| *slot != HOST_LEVER && *slot < DOC_SLOTS)
}

/// The `N` of `pN`.
fn bind_number(bind: &str) -> Option<usize> {
    let digits = bind.strip_prefix('p').filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))?;
    digits.parse().ok()
}

/// One declared user-param lever: `{name: "SYNC", bind: "p0", default: 0.3}`,
/// or `"SYNC"` / `{name: "SYNC" default: 0.3}` driving the param of its
/// place in `dials: [...]` ([`slot_for_place`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DialDecl {
    /// Knob legend, the whole word (a host's knob name steps its font
    /// down to fit it); a host shows it through [`shown_dial_name`].
    pub label: String,
    /// Which user slot it drives, in `0..USER_SLOTS` and never
    /// [`HOST_LEVER`]: p0..p2 → `self.user.xyz`, p4..p7 → `self.user_b`,
    /// p8..p11 → `self.user_c`.
    pub index: usize,
    /// Resting knob position 0..1 (display only — an untouched knob never
    /// overrides the document's own binding).
    pub default: f32,
}

impl DialDecl {
    fn new(label: &str, index: usize, default: f32) -> DialDecl {
        DialDecl { label: label.to_string(), index, default }
    }
}

/// A dial's name as a host shows it beside its knob: a kinetic kit's key
/// (`text_size`, the label TEXT_SIZE) with its underscores as spaces, TEXT
/// SIZE. The label itself stays what the document or kit wrote (the
/// gallery writes a document's list back with it).
pub fn shown_dial_name(label: &str) -> String {
    label.replace('_', " ")
}

/// `hooks` (a plain object of hook functions) as a subclass of `kind`'s
/// draw shader, the object `draw.<Base>{…}` would have made; `None` when the
/// base is not registered.
fn derive_hooks(vm: &mut ScriptVm, kind: LiveId, hooks: ScriptObject) -> Option<ScriptObject> {
    let modules = vm.modules();
    let draw = vm.heap().value(modules, live_id!(draw).into(), NoTrap).as_object()?;
    let base = vm.heap().value(draw, kind.into(), NoTrap);
    if base.is_err() || base.is_nil() {
        return None;
    }
    let derived = vm.heap_mut().new_with_proto(base);
    let mut fields = Vec::new();
    vm.heap().object_map_iter_ordered(hooks, |key, value| fields.push((key, value)));
    for (key, value) in fields {
        vm.heap_mut().set_value(derived, key, value, NoTrap);
    }
    Some(derived)
}

/// The byte of the `]` that closes the `dials:` list opened at `open` in
/// `rest`: quotes toggle a string, braces nest an entry, and the first `]`
/// outside both ends the list; `None` when nothing closes it. The reader
/// ([`dials_from_text`]) and the writer (`doc_edit::rewrite_dials`) both end
/// the block here, so they cannot disagree on where it ends.
pub fn dials_block_end(rest: &str, open: usize) -> Option<usize> {
    scan_dials_block(rest, open, |_| {})
}

/// [`dials_block_end`], calling `separator` with the byte of every `,` or
/// blank that lies between entries (outside a string and an entry).
fn scan_dials_block(rest: &str, open: usize, mut separator: impl FnMut(usize)) -> Option<usize> {
    let (mut depth, mut quoted) = (0usize, false);
    for (at, c) in rest[open + 1..].char_indices() {
        let at = open + 1 + at;
        match c {
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => depth = depth.saturating_sub(1),
            ',' | ' ' | '\n' | '\t' if !quoted && depth == 0 => separator(at),
            ']' if !quoted && depth == 0 => return Some(at),
            _ => {}
        }
    }
    None
}

/// The dials a document's `dials: [...]` declares, read from its text
/// without evaluating it (a library listing), by the evaluated reader's
/// rules: `{name: "NAME", bind: "p1", default: 0.3}`, or in the short form
/// `"NAME"` (resting at 0.5) and `{name: "NAME" default: 0.3}` driving the
/// slot of their place ([`slot_for_place`]), `nil` skipping a place; an
/// entry bound to p3 or past p11 is skipped, and the first [`MAX_DIALS`]
/// that remain are the dials, in list order.
/// `None` when the document has no `dials:` line or its list never closes;
/// the parsed document is the authority once loaded.
pub fn dials_from_text(source: &str) -> Option<Vec<DialDecl>> {
    let at = source.lines().position(|l| l.trim_start().starts_with("dials:"))?;
    let rest: String = source.lines().skip(at).collect::<Vec<_>>().join("\n");
    let open = rest.find('[')?;
    let mut cuts = vec![open];
    let close = scan_dials_block(&rest, open, |at| cuts.push(at))?;
    cuts.push(close);
    let field = |entry: &str, key: &str| {
        let at = entry.find(&format!("{key}:"))? + key.len() + 1;
        let value = entry[at..].trim_start();
        let end = if let Some(quoted) = value.strip_prefix('"') { quoted.find('"').map(|e| e + 2) } else { value.find(|c: char| c == ',' || c.is_whitespace() || c == '}') };
        Some(value[..end.unwrap_or(value.len())].trim().trim_matches('"').to_string())
    };
    let entries = cuts.windows(2).map(|cut| rest[cut[0] + 1..cut[1]].trim()).filter(|e| !e.is_empty());
    let dials = entries.enumerate().filter_map(|(place, entry)| {
        let (label, bind, default) = if entry.starts_with('"') {
            (entry.trim_matches('"').to_string(), None, 0.5)
        } else if entry.starts_with('{') {
            let default = field(entry, "default").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.5).clamp(0.0, 1.0);
            (field(entry, "name")?, field(entry, "bind"), default)
        } else {
            return None;
        };
        let index = match bind {
            Some(bind) => slot_for_bind(&bind)?,
            None => Some(slot_for_place(place)).filter(|slot| *slot < DOC_SLOTS)?,
        };
        (!label.is_empty()).then_some(DialDecl { label, index, default })
    });
    Some(dials.take(MAX_DIALS).collect())
}

/// The levers an engine's STOCK shader actually reads, for docs that do not
/// declare their own. An engine that reads no user params declares none —
/// the host hides those knobs rather than showing dead ones.
pub fn engine_default_dials(engine: &str) -> Vec<DialDecl> {
    let d = DialDecl::new;
    if let Some(kit) = super::engine_kit::find(engine) {
        return kit.dials.iter().map(|(label, index, rest)| d(label, *index, *rest)).collect();
    }
    match engine {
        _ => Vec::new(),
    }
}

pub struct EffectDoc {
    pub name: String,
    pub engine: Engine,
    pub warnings: Vec<String>,
    /// How the HOST engages this doc as the program transition along the
    /// crossfader — see [`EngageProfile`].
    pub engage: EngageProfile,

    pub speed: f32,
    /// `speed: "<binding>"` — the clock rate follows the music; the view
    /// INTEGRATES it (time stays continuous, never jumps).
    pub speed_anim: Option<Animatable>,
    pub beat_pulse: Animatable,
    /// Pulses per beat (2.0 = eighth notes at the VJ's clock).
    pub beat_rate: f32,
    /// Beats per bar for the `bar` signal.
    pub bar_beats: f32,
    pub sway: Animatable,
    pub sway_freq: Animatable,
    pub twist: Animatable,
    pub fog: Animatable,
    pub glow: Animatable,
    /// CONTENT COUPLING strength 0..1 (doc key `content`, animatable):
    /// how strongly the effect folds the live input0 video into its look.
    /// Reaches shaders as `self.fog.z`, PRE-GATED to 0 by the host when no
    /// REAL content is bound (the animated fallback pattern must never
    /// leak through a coupling — the standalone look stays classic).
    pub content: Animatable,
    pub grow: GrowMode,
    /// Beats per growth sweep.
    pub grow_beats: f32,
    /// THE CYCLE (`loop_secs`, const): the period in document seconds of
    /// the document's one loop, 1..=20, that the deck transport drives
    /// (effects/timeline.rs, "The three clocks"). `None`: no cycle, so no
    /// transport; a figure outside 1..20 gives none and a warning.
    pub loop_secs: Option<f64>,
    /// THE TIME RING (`time_ring:`, seconds, const; time_ring.rs): the
    /// view keeps that much of input 0's past for the document's shader
    /// (`self.ring_back(uv, secs)` on `draw.DrawVjFxScreenRing`), clamped
    /// to 0.5..4. A `screen` document's only: another engine has no ring.
    pub time_ring: Option<f32>,
    /// THE WIPE (`wipe: "<name>"`, wipe_library.rs): the gradient wipe the
    /// document's shader reads with `self.wipe_at(uv)` (on
    /// `draw.DrawVjFxScreenRing`, or `draw.DrawVjFxDuoWipe` for a two-deck
    /// transition), by its name in the wipes folder. None
    /// when the key is missing or empty; the host may pick another
    /// (`VjFxView::set_wipe`), and a name the folder lacks reads as none.
    pub wipe: Option<String>,
    /// Whether the document reads a wipe a host may give it: a `wipe:` line,
    /// whatever it names (an empty name too: the host chooses), or
    /// `wipe_input: 1` (Grid Shift). The host's wipe image
    /// (`VjFxView::set_wipe_image`) reaches a draw only then, or on a `grid`
    /// draw, which always reads one; the same facts as
    /// `seed::source_reads_wipe`, which shows a console's wipe row.
    pub reads_wipe: bool,
    /// Free user parameters p0..p11, reachable as `self.user` (p0..p3),
    /// `self.user_b` (p4..p7) and `self.user_c` (p8..p11) in shader hooks —
    /// the standard way a doc pipes a custom curve into its shader.
    pub params: [Animatable; USER_SLOTS],
    /// SELF-DESCRIBING DIALS: which of p0..p2 and p4..p11 mean something
    /// to THIS effect, by name, in the order a host's knobs take them (knob
    /// k drives the k-th entry) — hosts label real knobs from these instead
    /// of showing dead "P1/P2" dials. Up to [`MAX_DIALS`]; p3 is the host's
    /// lever ([`HOST_LEVER`]) and never a dial. Docs without a `dials:`
    /// block inherit their engine's default set (possibly empty).
    pub dials: Vec<DialDecl>,

    /// bg, a, b, c.
    pub palette: [Vec4f; 4],
    pub cam: CamCfg,
    /// "test" binds the gallery's generated test pattern; in the VJ app the
    /// channel's main content lands here.
    pub input0: Option<String>,
    /// The document's render graph: `post:` as passes and the display
    /// transform (graph_post.rs).
    pub post: super::graph_post::PostSpec,
    /// The `shader: { fx_color: fn()... }` object, applied onto the draw
    /// shader at load (recompiles it with the document's hooks).
    pub shader_hooks: Option<ScriptObjectRef>,
    /// The `frame: fn(fx){...}` per-frame tick (emitters engine).
    pub frame_fn: Option<ScriptObjectRef>,
    /// Who wrote it: `Host` only for a bundled document's text; the
    /// engine's kernels run under it (engine_kit.rs `run_kernel`).
    pub origin: Origin,
    /// The document's `seed:` as read (+1), for the view's text picks.
    pub seed: u64,

    // -- TEXT. Read for EVERY engine: a kinetic document shows it on its
    // kit, and any document may say `input0: "text"` and get the picked text
    // as its input picture (kinetic_host.rs).
    /// What to show: `text`, `text_source`, `rss`, `text_file`, `pick`,
    /// `pick_beats`, `pick_count`, `case`.
    pub text_request: TextRequest,
}

/// The text request keys (design section 3), read once per document: the
/// text engine and the text texture share them. Forgiving like the rest:
/// an unknown word warns and keeps the default.
fn read_text_request(r: &mut Reader) -> TextRequest {
    let mut req = TextRequest::default();
    if let Some(text) = r.string(live_id!(text)) {
        req.literal = text;
    }
    if let Some(source) = r.string(live_id!(text_source)) {
        let source = source.trim().to_ascii_lowercase();
        if !text_feed::known_source(&source) {
            r.warnings.push(format!(
                "text_source '{source}' unknown ({}) — showing text:",
                text_feed::SOURCES.join("/")
            ));
        }
        req.source = source;
    }
    req.rss_url = r.string(live_id!(rss)).filter(|u| !u.trim().is_empty());
    req.file_path = r.string(live_id!(text_file)).filter(|p| !p.trim().is_empty());
    if req.source == "rss" && req.rss_url.is_none() {
        r.warnings.push("text_source 'rss' needs rss: \"<feed url>\" — showing text:".to_string());
    }
    if req.source == "file" && req.file_path.is_none() {
        r.warnings.push("text_source 'file' needs text_file: \"<path>\" — showing text:".to_string());
    }
    if let Some(pick) = r.string(live_id!(pick)) {
        match TextPickMode::parse(&pick) {
            Some(p) => req.pick = Some(p),
            None => r.warnings.push(format!(
                "pick '{pick}' unknown (all/sequential/random_line/random_word/shuffle)"
            )),
        }
    }
    req.pick_beats = r.f32(live_id!(pick_beats), text_feed::DEFAULT_PICK_BEATS);
    if !req.pick_beats.is_finite() {
        req.pick_beats = text_feed::DEFAULT_PICK_BEATS;
    }
    req.pick_count = r.usize(live_id!(pick_count), text_feed::DEFAULT_PICK_COUNT).clamp(1, text_feed::MAX_PICK_COUNT);
    if let Some(case) = r.string(live_id!(case)) {
        match TextCase::parse(&case) {
            Some(c) => req.case = c,
            None => r.warnings.push(format!("case '{case}' unknown (as_is/upper/lower)")),
        }
    }
    // The character scramble (text_feed.rs "Scramble"): beats a changed
    // pick decodes over, and the junk alphabet.
    let scramble = r.f32(live_id!(scramble_beats), 0.0);
    req.scramble_beats = if scramble.is_finite() && scramble > 0.0 {
        if scramble > text_feed::MAX_SCRAMBLE_BEATS {
            r.warnings.push(format!(
                "scramble_beats {scramble} clamped to {}",
                text_feed::MAX_SCRAMBLE_BEATS
            ));
        }
        scramble.min(text_feed::MAX_SCRAMBLE_BEATS)
    } else {
        0.0
    };
    if let Some(chars) = r.string(live_id!(scramble_chars)) {
        if chars.chars().any(|c| !c.is_whitespace()) {
            req.scramble_chars = chars;
        } else {
            r.warnings.push("scramble_chars has no characters — using the default junk".to_string());
        }
    }
    req
}

/// TRANSITION ENGAGE PROFILE — declared per doc as `engage: "triangle" |
/// "ramp"`.
///
/// * `Triangle` (default): engagement is the fader triangle — zero at both
///   ends, full at mid. Right for TIMED moves (wipe/dissolve/iris/push):
///   their t=0/t=1 endpoints ARE the plain decks, so the rest state at
///   either end is exact and free.
/// * `Ramp`: engagement rises with the fader and STAYS full at B's end —
///   `min(2·mix, 1)`. Right for OVERLAY/KEY docs (luma key, chroma key,
///   additive, PiP…): riding the fader to the end must leave the KEYED
///   COMPOSITE up, never flick the base layer off — full fader means "key
///   fully applied", and only the A end is the plain deck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngageProfile {
    #[default]
    Triangle,
    Ramp,
}


impl EffectDoc {
    /// Evaluate `source` and read the doc. `key` names the document slot;
    /// the module file it evaluates under is CONTENT-ADDRESSED (key + a
    /// hash of the source). This is load-bearing, not cosmetic: the draw
    /// system caches compiled shaders by the hook functions' instruction
    /// pointers (`makepad_script::shader_compile::shader_functions_hash`), and a module
    /// re-evaluated under the SAME file name lands its closures on the
    /// SAME ips — so loading doc B into a slot that held doc A (or
    /// rendering thumbnails through one shared key) would silently REUSE
    /// A's compiled `trans`/`fx_color` shader ("every transition is a
    /// wipe"). A distinct file per distinct content gives distinct ips;
    /// reloading identical content maps to the same module, so nothing
    /// accretes in the steady state.
    ///
    /// The document runs as untrusted code (`Origin::Store`) unless its
    /// text is a bundled document's: see [`EffectDoc::parse_from`].
    pub fn parse(vm: &mut ScriptVm, key: &str, source: &str) -> Result<EffectDoc, String> {
        Self::parse_from(vm, key, source, Origin::Store)
    }

    /// [`EffectDoc::parse`] for a document from `origin` (the store, an
    /// AI, a LAN peer, a livecode file). Only a bundled in-repo document
    /// runs trusted: its text is one of the bundled table's, whatever
    /// `origin` says; any other text keeps an untrusted origin (a `Host`
    /// claim for it becomes `Store`), and its kernels run as admitted jobs.
    pub fn parse_from(vm: &mut ScriptVm, key: &str, source: &str, origin: Origin) -> Result<EffectDoc, String> {
        let origin = if super::seed::is_bundled_text(source) {
            Origin::Host
        } else if origin.untrusted() {
            origin
        } else {
            Origin::Store
        };
        let mut doc = Self::parse_text(vm, key, source)?;
        doc.origin = origin;
        if let super::engines::Engine::Kit(e) = &mut doc.engine {
            e.origin = origin;
        }
        Ok(doc)
    }

    fn parse_text(vm: &mut ScriptVm, key: &str, source: &str) -> Result<EffectDoc, String> {
        // The prelude's `mod.shared` (registered with the draw shaders; a
        // host that parses before registering them gets it here).
        if makepad_script_compute::module::register_shared_std(vm) {
            makepad_tween_script::install_ease(vm);
        }
        register_vjlib(vm);
        super::graph_post::install(vm);
        let content = LiveId(LiveId::SEED).bytes_append(source.as_bytes());
        let script_mod = ScriptMod::new("", "", &format!("vjfx://{key}/{:016x}", content.0), 0, 0, &format!("{DOC_PRELUDE}{source}"), &[]);
        vm.capture_errors();
        let (value, _) = vm.eval_bounded(&EvalLimits::DOC_LOAD, |vm| vm.eval(script_mod));
        let errors = vm.take_errors();
        if value.is_err() || !errors.is_empty() {
            return Err(format!(
                "effect doc failed to evaluate: {}",
                if errors.is_empty() { "(unknown error)".to_string() } else { errors.join("; ") }
            ));
        }
        let Some(obj) = value.as_object() else {
            return Err(
                "effect doc must end with one { … } object (its last expression)".to_string()
            );
        };
        let mut r = Reader { vm, obj, warnings: Vec::new() };

        let name = r.string(live_id!(name)).unwrap_or_else(|| key.to_string());
        let engine_name = r.string(live_id!(engine)).unwrap_or_default();
        // A binding `seed:` is a kit's: its kernels read it every frame
        // (engine_kit.rs); the rest of the document sees seed 1.
        let seed_bound = r.value(live_id!(seed)).is_string_like();
        let seed = if seed_bound { 1 } else { r.f32(live_id!(seed), 1.0).max(0.0) as u64 + 1 };

        // -- text (shared by the text engine and `input0: "text"`) ---------
        let text_request = read_text_request(&mut r);

        // -- engine ---------------------------------------------------------
        // A family written as a kit (engine_kit.rs) wins over a Rust arm of
        // the same name; an edited kit file reloads first.
        super::engine_kit::refresh(r.vm);
        let engine = match engine_name.as_str() {
            _ if super::engine_kit::find(&engine_name).is_some() => {
                let def = super::engine_kit::find(&engine_name).unwrap();
                Engine::Kit(super::engine_kit::KitEngine::from_doc(def, &mut r, seed))
            }
            // THE KINETIC ENGINE: a kinetic kit by name (makepad-kinetic-kits),
            // the text request keys above for its words.
            "kinetic" => {
                if seed_bound {
                    r.warnings.push("seed: a binding drives only a kit family's kernels; this one reads seed 1".to_string());
                }
                let kit = r.string(live_id!(kit)).unwrap_or_default();
                match makepad_kinetic_kits::kit(kit.trim()) {
                    Some(source) => Engine::Kinetic(super::kinetic_host::KineticSpec::read(r.vm, kit.trim(), source)),
                    None => return Err(format!("engine 'kinetic': no kinetic kit `{}` (engine/resources/kits/kinetic)", kit.trim())),
                }
            }
            other => {
                if let Some(err) = super::engine_kit::kit_error(other) {
                    return Err(format!("engine '{other}': its kit did not load: {err}"));
                }
                return Err(format!(
                    "engine '{other}' unknown — one of kinetic, {}",
                    super::engine_kit::engine_names().join(", ")
                ));
            }
        };

        // -- shared animation (all animatable: number or binding string) ----
        let (speed, speed_anim) = match r.anim(live_id!(speed), 1.0) {
            Animatable::Const(v) => (v, None),
            bound => (1.0, Some(bound)),
        };
        let beat_pulse = r.anim(live_id!(beat_pulse), 0.5);
        let beat_rate = r.f32(live_id!(beat_rate), 1.0).clamp(0.05, 8.0);
        let bar_beats = r.f32(live_id!(bar_beats), 4.0).clamp(1.0, 32.0);
        let sway = r.anim(live_id!(sway), 0.4);
        let sway_freq = r.anim(live_id!(sway_freq), 0.9);
        let twist = r.anim(live_id!(twist), 0.0);
        let fog = r.anim(live_id!(fog), 0.045);
        let glow = r.anim(live_id!(glow), 1.0);
        // Content coupling strength (`content:` — number or binding). The
        // 0.75 default is the ENGINE-TUNED sweet spot: THE BAR IS THAT A
        // VIEWER INSTANTLY SEES THE VIDEO PLAYING IN THE EFFECT — a
        // picture, not a tint (the first 0.5 pass read as a wash and was
        // rejected). Every family scales its own coupling around it: 0.75
        // = the video plainly there with the effect's identity still on
        // top, 1.0 = video-dominant, 0 = the exact classic look.
        let content = r.anim(live_id!(content), 0.75);
        let grow = match r.string(live_id!(grow)).as_deref() {
            None | Some("off") => GrowMode::Off,
            Some("loop") => GrowMode::Loop,
            Some("pingpong") => GrowMode::PingPong,
            Some(other) => {
                r.warnings.push(format!("grow '{other}' unknown (off/loop/pingpong)"));
                GrowMode::Off
            }
        };
        let grow_beats = r.f32(live_id!(grow_beats), 8.0).clamp(0.5, 64.0);
        let loop_value = r.value(live_id!(loop_secs));
        let loop_secs = if loop_value.is_nil() {
            None
        } else {
            let numeric = NumericValue::from_script_value_heap(r.vm.heap(), loop_value, Default::default());
            match numeric.kind() {
                NumericValueTag::F64 => {
                    let raw = numeric.as_f64().unwrap();
                    let period = super::timeline::loop_secs_of(raw);
                    if period.is_none() {
                        r.warnings.push(format!("loop_secs {raw}: a cycle is 1 to 20 seconds, so there is none"));
                    }
                    period
                }
                _ => {
                    r.warnings.push("loop_secs: expected a number".to_string());
                    None
                }
            }
        };
        let ring_value = r.value(live_id!(time_ring));
        let time_ring = if ring_value.is_nil() {
            None
        } else if engine.name() != "screen" {
            r.warnings.push(format!("time_ring: only a screen document reads a ring; `{}` ignores it", engine.name()));
            None
        } else {
            // A written number only: the conversion would cast a string
            // ("4") to one, and the text scan (admit.rs), which reserves
            // the ring's targets, reads no ring from a string.
            match NumericValue::from_script_value_heap(r.vm.heap(), ring_value, Default::default()) {
                NumericValue::F64(raw) if raw.is_finite() && ring_value.is_number() => Some((raw as f32).clamp(super::time_ring::RING_MIN_SECS, super::time_ring::RING_MAX_SECS)),
                _ => {
                    r.warnings.push("time_ring: expected a number of seconds".to_string());
                    None
                }
            }
        };
        // The wipe by name, a string only: a number or an object is no
        // name the folder could hold. Any engine may carry one; only a
        // shader that calls `wipe_at` reads it.
        let wipe_value = r.value(live_id!(wipe));
        let wipe = if wipe_value.is_nil() {
            None
        } else if wipe_value.is_string_like() {
            r.vm.heap_mut().cast_to_owned_string(wipe_value, "vjfx wipe").map(|name| name.trim().to_string()).filter(|name| !name.is_empty())
        } else {
            r.warnings.push("wipe: expected the wipe's name as a string".to_string());
            None
        };
        // Whether a host's wipe reaches the document: a `wipe:` line of any
        // kind (the empty name of 723 Time Wipe parses to no wipe above, yet
        // its shader reads one), or `wipe_input:` other than 0.
        let wipe_input = r.value(live_id!(wipe_input));
        let reads_wipe = !wipe_value.is_nil()
            || match wipe_input.as_bool() {
                Some(on) => on,
                None => r.f32(live_id!(wipe_input), 0.0) != 0.0,
            };
        // Parsed BELOW (dial declarations), used here: a doc that declares
        // a dial default but never sets `p_i:` must BEHAVE at that default
        // — the knob face and the shader value must be the same number.
        // (The wipe's SOFT dial said 0.15 while the shader ran 0.0.)
        let params;

        // -- palette --------------------------------------------------------
        let palette = [
            r.color(live_id!(color_bg), vec4(0.01, 0.012, 0.03, 1.0)),
            r.color(live_id!(color_a), vec4(0.28, 0.94, 1.0, 1.0)),
            r.color(live_id!(color_b), vec4(1.0, 0.25, 0.63, 1.0)),
            r.color(live_id!(color_c), vec4(1.0, 1.0, 1.0, 1.0)),
        ];

        // -- camera ---------------------------------------------------------
        // Number = constant (the classic path); binding string = animated.
        let split = |a: Animatable| match a {
            Animatable::Const(v) => (v, None),
            bound => (f32::NAN, Some(bound)),
        };
        let (dist, dist_anim) = split(r.anim(live_id!(cam_dist), -1.0));
        let (height, height_anim) = split(r.anim(live_id!(cam_height), f32::NAN));
        let (orbit, orbit_anim) = split(r.anim(live_id!(cam_orbit), 0.12));
        let (fov, fov_anim) = split(r.anim(live_id!(cam_fov), 50.0));
        let cut = match r.anim(live_id!(cam_cut), 0.0) {
            Animatable::Const(_) => None,
            bound => Some(bound),
        };
        let cam = CamCfg {
            dist: (dist > 0.0).then_some(dist),
            height: height.is_finite().then_some(height),
            // A bound orbit keeps the constant at "not the default" so the
            // front-on families hand it to the orbit rig.
            orbit: if orbit_anim.is_some() { 0.0 } else if orbit.is_finite() { orbit } else { 0.12 },
            fov: if fov.is_finite() { fov.clamp(20.0, 120.0) } else { 50.0 },
            dist_anim,
            height_anim,
            orbit_anim,
            fov_anim,
            cut,
        };

        let input0 = r.string(live_id!(input0));

        if input0.as_deref() == Some("text")
            && text_request.source == "literal"
            && text_request.literal.trim().is_empty()
        {
            r.warnings.push("input0 \"text\" with no text: and no text_source — blank".to_string());
        }

        // -- post: `post:` kits and passes, `tone:`, `exposure:` — all
        // Splash on the render graph (graph_post.rs).
        let post = super::graph_post::read(&mut r);

        // -- shader hooks + frame tick --------------------------------------
        // The hooks object must SUBCLASS the engine's draw shader
        // (`shader: draw.DrawVjFxMesh { fx_color: fn()... }`): applying a
        // plain `{...}` would REPLACE the whole shader def and leave it
        // without a vertex function — the one structurally fatal mistake,
        // so a plain one is subclassed here from the engine's base.
        let shader_hooks = {
            let v = r.value(live_id!(shader));
            match v.as_object() {
                Some(obj) => {
                    let has_vertex =
                        !r.vm.heap().value(obj, live_id!(vertex).into(), NoTrap).is_err();
                    // A plain `shader: {…}` of hooks subclasses the engine's
                    // own draw shader: the base the long form names.
                    let kind = engine.draw_shader();
                    let derived = if has_vertex { None } else { derive_hooks(r.vm, kind, obj) };
                    if has_vertex {
                        Some(r.vm.heap_mut().new_object_ref(obj))
                    } else if let Some(derived) = derived {
                        Some(r.vm.heap_mut().new_object_ref(derived))
                    } else {
                        r.warnings.push(
                            "shader: must subclass the engine's draw shader — write \
                             shader: draw.DrawVjFxMesh { fx_color: fn()... } (or the \
                             engine's shader type); ignored"
                                .to_string(),
                        );
                        None
                    }
                }
                None => None,
            }
        };
        // The ring and its shader go together. A ring whose shader does not
        // derive from `DrawVjFxScreenRing` is recorded and charged with
        // nothing to read it; that shader with no ring always shows the
        // live picture. Whether the shader reads a ring is whether its
        // prototype chain reaches the `ring_tex` slot, the one the view
        // binds the ring to by name.
        let reads_ring = shader_hooks.as_ref().is_some_and(|hooks| {
            let slot = r.vm.heap().value(hooks.as_object(), live_id!(ring_tex).into(), NoTrap);
            !(slot.is_err() || slot.is_nil())
        });
        if time_ring.is_some() && !reads_ring {
            r.warnings.push(
                "time_ring: the shader does not derive from draw.DrawVjFxScreenRing, so nothing \
                 reads the ring it records and is charged for"
                    .to_string(),
            );
        } else if reads_ring && time_ring.is_none() && ring_value.is_nil() {
            r.warnings.push(
                "shader: draw.DrawVjFxScreenRing reads a time ring, but the document declares no \
                 time_ring:, so it always shows the live picture"
                    .to_string(),
            );
        }
        let frame_fn = {
            let v = r.value(live_id!(frame));
            v.as_object().map(|obj| r.vm.heap_mut().new_object_ref(obj))
        };
        // The tick is a pure function of its snapshot: what it can reach
        // of the document is frozen, so no state carries between frames.
        if let Some(f) = &frame_fn {
            r.vm.freeze_document(&[f.as_object().into()]);
        }
        if frame_fn.is_some() && !matches!(&engine, Engine::Kit(e) if e.def.script.is_some()) {
            r.warnings
                .push("frame: tick is only run by an engine whose kit takes a script (emitters)".to_string());
        }

        // -- dial declarations ----------------------------------------------
        // dials: [{name: "SYNC", bind: "p0", default: 0.3}, ...], up to ten
        // on p0..p2 and p4..p11, in the order the host's knobs take them —
        // see [`Reader::dials`]. No block = the engine's default set.
        let mut dials = r.dials(live_id!(dials));
        if dials.is_empty() {
            dials = match &engine {
                Engine::Kinetic(k) => k.dials.clone(),
                _ => engine_default_dials(&engine_name),
            };
        }
        let mut p_defaults = [0.0f32; USER_SLOTS];
        for dial in &dials {
            p_defaults[dial.index] = dial.default;
        }
        let p_keys: [LiveId; USER_SLOTS] = [
            live_id!(p0), live_id!(p1), live_id!(p2), live_id!(p3),
            live_id!(p4), live_id!(p5), live_id!(p6), live_id!(p7),
            live_id!(p8), live_id!(p9), live_id!(p10), live_id!(p11),
            live_id!(p12), live_id!(p13), live_id!(p14), live_id!(p15),
            live_id!(p16),
        ];
        params = std::array::from_fn(|i| r.anim(p_keys[i], p_defaults[i]));

        // -- engage profile -------------------------------------------------
        // engage: "triangle" (default) | "ramp" — how the host rides this
        // doc along the crossfader when it sits in the TRANSITION slot.
        let engage = match r.string(live_id!(engage)).as_deref() {
            None | Some("triangle") => EngageProfile::Triangle,
            Some("ramp") => EngageProfile::Ramp,
            Some(other) => {
                r.warnings
                    .push(format!("engage '{other}' unknown (triangle/ramp)"));
                EngageProfile::Triangle
            }
        };

        let warnings = std::mem::take(&mut r.warnings);
        Ok(EffectDoc {
            name,
            origin: Origin::Store,
            engine,
            warnings,
            engage,
            speed,
            speed_anim,
            beat_pulse,
            beat_rate,
            bar_beats,
            sway,
            sway_freq,
            twist,
            fog,
            glow,
            content,
            grow,
            grow_beats,
            loop_secs,
            time_ring,
            wipe,
            reads_wipe,
            params,
            dials,
            palette,
            cam,
            input0,
            post,
            shader_hooks,
            frame_fn,
            seed,
            text_request,
        })
    }

}


/// A `Cx` with the widget library and the effects registered (the
/// document prelude's modules, the family bases and the kits): documents
/// parse on it the way the view loads them, with no window.
#[cfg(test)]
pub(crate) fn test_cx() -> Cx {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.with_vm(makepad_widgets::script_mod);
    cx.with_vm(super::script_mod);
    cx
}

/// `source` evaluated as the view loads a document; one that does not
/// evaluate fails the test with the evaluator's own words.
#[cfg(test)]
pub(crate) fn test_doc(cx: &mut Cx, source: &str) -> EffectDoc {
    cx.with_vm(|vm| EffectDoc::parse(vm, "test", source)).unwrap_or_else(|e| panic!("{e}"))
}



#[cfg(test)]
mod dial_tests {
    use super::*;

    fn doc(dials: &str) -> String {
        format!("{{\n    name: \"dials\"\n    engine: \"screen\"\n    dials: {dials}\n}}")
    }

    #[test]
    fn a_dial_drives_the_param_of_its_place() {
        let mut cx = test_cx();
        let source = doc(r#"["SYNC", {name: "SOFT" default: 0.15}, nil, "DRIVE"]"#);
        let d = test_doc(&mut cx, &source);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        // The fourth place is p4: the short form skips the host's lever.
        let want = vec![DialDecl::new("SYNC", 0, 0.5), DialDecl::new("SOFT", 1, 0.15), DialDecl::new("DRIVE", 4, 0.5)];
        assert_eq!(d.dials, want);
        // An untouched param rests at its dial's default.
        let rest: Vec<f32> = d.params.iter().map(|p| match p {
            Animatable::Const(v) => *v,
            Animatable::Bound(_) => f32::NAN,
        }).collect();
        assert_eq!(rest, [0.5, 0.15, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        // The library's text reader agrees with the parsed document.
        assert_eq!(dials_from_text(&source), Some(want));
    }

    #[test]
    fn the_bind_form_and_the_short_form_read_the_same() {
        let mut cx = test_cx();
        let long = doc(r#"[{name: "SYNC", bind: "p0", default: 0.5}, {name: "SOFT", bind: "p1", default: 0.15}, {name: "DRIVE", bind: "p4", default: 0.5}]"#);
        let short = doc(r#"["SYNC", {name: "SOFT" default: 0.15}, nil, "DRIVE"]"#);
        let (a, b) = (test_doc(&mut cx, &long), test_doc(&mut cx, &short));
        assert!(a.warnings.is_empty() && b.warnings.is_empty(), "{:?} {:?}", a.warnings, b.warnings);
        assert_eq!(a.dials, b.dials);
        assert_eq!(dials_from_text(&long), Some(a.dials.clone()));
        // `bind` wins over the place, as it always has.
        let moved = test_doc(&mut cx, &doc(r#"[{name: "HOP", bind: "p2", default: 0.5}]"#));
        assert_eq!(moved.dials, vec![DialDecl::new("HOP", 2, 0.5)]);
        assert_eq!(dials_from_text(&doc(r#"[{name: "HOP", bind: "p2", default: 0.5}]"#)), Some(moved.dials));
        // A bad entry is skipped with a warning.
        let bad = test_doc(&mut cx, &doc(r#"[{name: "RUSH", bind: "p12"}, 7]"#));
        assert!(bad.dials.is_empty() || bad.dials == engine_default_dials("screen"));
        assert!(bad.warnings.iter().any(|w| w.contains("each entry is")), "{:?}", bad.warnings);
    }

    /// A host shows a kit key's underscores as spaces; any other name as
    /// it is written.
    #[test]
    fn a_dial_name_shows_its_underscores_as_spaces() {
        assert_eq!(shown_dial_name("TEXT_SIZE"), "TEXT SIZE");
        assert_eq!(shown_dial_name("COPIES_SHOWN"), "COPIES SHOWN");
        assert_eq!(shown_dial_name("END X"), "END X");
        assert_eq!(shown_dial_name("AMPLITUDE"), "AMPLITUDE");
        assert_eq!(shown_dial_name(""), "");
    }

    #[test]
    fn ten_dials_read_in_order_and_p3_is_refused() {
        let text = doc(r#"[{name: "A", bind: "p0"}, {name: "B", bind: "p1"}, {name: "C", bind: "p2"}, {name: "D", bind: "p4"}, {name: "E", bind: "p5"}, {name: "F", bind: "p6"}, {name: "G", bind: "p7"}, {name: "H", bind: "p8"}, {name: "I", bind: "p9"}, {name: "J", bind: "p10"}, {name: "K", bind: "p11"}]"#);
        let dials = dials_from_text(&text).unwrap();
        assert_eq!(dials.len(), 10, "the eleventh is dropped");
        assert_eq!(dials.iter().map(|d| d.index).collect::<Vec<_>>(), vec![0, 1, 2, 4, 5, 6, 7, 8, 9, 10]);
        let lever = doc(r#"[{name: "A", bind: "p3"}, "B", "C", "D", "E"]"#);
        let dials = dials_from_text(&lever).unwrap();
        assert_eq!(dials.iter().map(|d| (d.label.as_str(), d.index)).collect::<Vec<_>>(), vec![("B", 1), ("C", 2), ("D", 4), ("E", 5)], "p3 skipped; short form skips the lever slot");
    }

    /// The evaluated document reads the same lists as the text reader, and
    /// says what it dropped.
    #[test]
    fn ten_dials_evaluate_in_order_and_p3_is_refused() {
        let mut cx = test_cx();
        let text = doc(r#"[{name: "A", bind: "p0"}, {name: "B", bind: "p1"}, {name: "C", bind: "p2"}, {name: "D", bind: "p4"}, {name: "E", bind: "p5"}, {name: "F", bind: "p6"}, {name: "G", bind: "p7"}, {name: "H", bind: "p8"}, {name: "I", bind: "p9"}, {name: "J", bind: "p10"}, {name: "K", bind: "p11"}]"#);
        let d = test_doc(&mut cx, &text);
        assert_eq!(d.dials.len(), 10, "the eleventh is dropped");
        assert_eq!(d.dials.iter().map(|d| d.index).collect::<Vec<_>>(), vec![0, 1, 2, 4, 5, 6, 7, 8, 9, 10]);
        assert!(d.warnings.iter().any(|w| w.contains("extras dropped")), "{:?}", d.warnings);
        assert_eq!(dials_from_text(&text), Some(d.dials.clone()));
        let lever = doc(r#"[{name: "A", bind: "p3"}, "B", "C", "D", "E"]"#);
        let d = test_doc(&mut cx, &lever);
        assert_eq!(d.dials.iter().map(|d| (d.label.as_str(), d.index)).collect::<Vec<_>>(), vec![("B", 1), ("C", 2), ("D", 4), ("E", 5)], "p3 skipped; short form skips the lever slot");
        assert!(d.warnings.iter().any(|w| w.contains("lever")), "{:?}", d.warnings);
        assert_eq!(dials_from_text(&lever), Some(d.dials.clone()));
        // The short form runs out at p11: an eleventh place has no slot.
        let long = doc(r#"[nil, nil, "A", "B", "C", "D", "E", "F", "G", "H", "I", "J"]"#);
        let d = test_doc(&mut cx, &long);
        assert_eq!(d.dials.iter().map(|d| d.index).collect::<Vec<_>>(), vec![2, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert!(d.warnings.iter().any(|w| w.contains("each entry is")), "{:?}", d.warnings);
        assert_eq!(dials_from_text(&long), Some(d.dials.clone()));
    }

    #[test]
    fn the_short_form_skips_the_lever() {
        assert_eq!((0..11).map(slot_for_place).collect::<Vec<_>>(), vec![0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert!((0..MAX_DIALS).all(|place| slot_for_place(place) != HOST_LEVER && slot_for_place(place) < USER_SLOTS));
        assert!(MIN_DIALS <= MAX_DIALS && MAX_DIALS < USER_SLOTS);
    }

    /// A kit's stock dials read as a document's do: by place, the short
    /// form skipping the lever (a fourth entry drives p4), and a list that
    /// mixes names and objects keeps every entry's place. Each kit is
    /// held to its own list (the kits are authored to four or more), read
    /// from its text the way a document's is, with its stock entries first.
    #[test]
    fn kit_dials_take_their_places_and_skip_the_lever() {
        let _cx = test_cx();
        let slots = |engine: &str| engine_default_dials(engine).into_iter().map(|d| (d.label, d.index, d.default)).collect::<Vec<_>>();
        let named = |list: &[(&str, usize, f32)]| list.iter().map(|(l, i, d)| (l.to_string(), *i, *d)).collect::<Vec<_>>();
        let stock: [(&str, &[(&str, usize, f32)]); 4] = [
            ("city", &[("DENSITY", 0, 0.5), ("SPEED", 1, 0.5), ("GLOW", 2, 0.5)]),
            // the short form: a fourth entry drives p4, past the lever
            ("scope", &[("GAIN", 0, 0.0), ("BEAM", 1, 0.0), ("DEPTH", 2, 0.0), ("MORPH", 4, 0.0)]),
            ("domino", &[("NUDGE", 0, 0.5), ("WAVE", 1, 0.5), ("GLOW", 2, 0.5)]),
            // names and objects mixed: "HEAT" and "GLOW" keep places 1 and 2
            ("pipes", &[("FRONT", 0, 0.0), ("HEAT", 1, 0.5), ("GLOW", 2, 0.5)]),
        ];
        for (engine, head) in stock {
            let got = slots(engine);
            let text = super::super::engine_kit::BUNDLED.iter().find(|(e, _)| *e == engine).map(|(_, t)| *t).unwrap_or_else(|| panic!("{engine} is a bundled kit"));
            let listed = dials_from_text(text).unwrap_or_else(|| panic!("{engine}: the kit declares a list"));
            assert_eq!(got, listed.into_iter().map(|d| (d.label, d.index, d.default)).collect::<Vec<_>>(), "{engine}: the kit's list, read as a document's text is");
            assert!(got.starts_with(&named(head)), "{engine}: the stock entries first, on their places: {got:?}");
            assert!(got.iter().all(|(_, slot, _)| *slot != HOST_LEVER && *slot < USER_SLOTS), "{engine}: no dial on the lever: {got:?}");
            assert!((MIN_DIALS..=MAX_DIALS).contains(&got.len()), "{engine}: {} dials", got.len());
        }
    }

    /// The writer ends a `dials:` block where the reader does: a `]` in a
    /// string or an entry does not end it.
    #[test]
    fn the_dials_block_ends_at_the_first_bracket_outside_strings_and_entries() {
        let rest = r#"dials: [{name: "A]", bind: "p0"}, "B]", {name: "C" x: [1]}] post: []"#;
        let open = rest.find('[').unwrap();
        assert_eq!(dials_block_end(rest, open), Some(rest.find("] post").unwrap()));
        assert_eq!(dials_block_end("dials: [\"A\"", 7), None);
    }
}

#[cfg(test)]
mod hook_tests {
    use super::*;

    #[test]
    fn the_shared_stdlib_is_in_scope_and_a_document_name_wins() {
        let mut cx = test_cx();
        let d = test_doc(&mut cx, "{\n    name: \"std\"\n    engine: \"screen\"\n    p0: knob(0.5)\n    p1: luma(vec3(1.0, 1.0, 1.0))\n}");
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let v = |a: &Animatable| match a { Animatable::Const(v) => *v, Animatable::Bound(_) => f32::NAN };
        assert!((v(&d.params[0]) - 1.0).abs() < 1e-6 && (v(&d.params[1]) - 1.0).abs() < 1e-3);
        let own = test_doc(&mut cx, "let knob = fn(x) { return 7.0 }\n{\n    name: \"own\"\n    engine: \"screen\"\n    p0: knob(0.5)\n}");
        assert_eq!(v(&own.params[0]), 7.0);
    }

    /// The GPU sim documents keep their own update code on the kits: the
    /// starling tide's `update:` force hook reaches the simswarm kit's
    /// "state" pass, the suminagashi's advect pixel the fluid kit's
    /// "advect" pass (Splash functions the kit places among the pass's
    /// helpers and as its pixel).
    #[test]
    fn sim_documents_keep_their_update_shaders() {
        let mut cx = test_cx();
        for (stem, pass, own) in [("304_flow_starling_tide", "state", "roost"), ("305_flow_suminagashi", "advect", "fn()")] {
            let (_, source) = super::super::seed::bundled_presets().iter().find(|(s, _)| *s == stem).expect(stem);
            let doc = test_doc(&mut cx, source);
            assert!(doc.warnings.is_empty(), "{stem}: {:?}", doc.warnings);
            let p = doc.post.passes.iter().find(|p| p.decl.name.as_deref() == Some(pass)).unwrap_or_else(|| panic!("{stem}: no `{pass}` pass"));
            assert!(p.decl.helpers.iter().any(|h| h.code.text().contains(own)) || p.decl.pixel.text().contains(own), "{stem}: its own update code is not in `{pass}`");
        }
    }

    #[test]
    fn plain_hooks_subclass_the_engines_draw_shader() {
        let mut cx = test_cx();
        cx.with_vm(super::super::script_mod);
        let hooks = "fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return vec4(uv, 0.0, 1.0) }";
        for base in ["draw.DrawVjFxScreen ", ""] {
            let source = format!("{{\n    name: \"hooks\"\n    engine: \"screen\"\n    shader: {base}{{ {hooks} }}\n}}");
            let doc = test_doc(&mut cx, &source);
            assert!(doc.warnings.is_empty(), "{base:?}: {:?}", doc.warnings);
            let obj = doc.shader_hooks.as_ref().expect("hooks").as_object();
            // The derived object reaches the base's vertex function, and keeps the document's hook.
            cx.with_vm(|vm| {
                assert!(!vm.bx.heap_ref().value(obj, live_id!(vertex).into(), NoTrap).is_err(), "{base:?}");
                assert!(vm.bx.heap_ref().value(obj, live_id!(fx_color).into(), NoTrap).as_object().is_some(), "{base:?}");
            });
        }
    }
}

#[cfg(test)]
mod time_ring_tests {
    use super::*;

    fn parse(source: &str) -> EffectDoc {
        let mut cx = test_cx();
        cx.with_vm(|vm| EffectDoc::parse(vm, "ring test", source)).expect("parses")
    }

    #[test]
    fn a_screen_document_declares_its_ring_in_seconds() {
        assert_eq!(parse(r#"{ name: "r" engine: "screen" time_ring: 4 }"#).time_ring, Some(4.0));
        assert_eq!(parse(r#"{ name: "r" engine: "screen" time_ring: 0.1 }"#).time_ring, Some(0.5));
        assert_eq!(parse(r#"{ name: "r" engine: "screen" time_ring: 12 }"#).time_ring, Some(4.0));
        assert_eq!(parse(r#"{ name: "r" engine: "screen" }"#).time_ring, None);
    }

    /// The wipe is a name: trimmed, empty is none, and anything but a
    /// string is none with a warning. Any engine carries it.
    #[test]
    fn a_document_names_its_wipe() {
        assert_eq!(parse(r#"{ name: "w" engine: "screen" wipe: "polka" }"#).wipe.as_deref(), Some("polka"));
        assert_eq!(parse(r#"{ name: "w" engine: "screen" wipe: " clock work " }"#).wipe.as_deref(), Some("clock work"));
        assert_eq!(parse(r#"{ name: "w" engine: "tunnel" wipe: "polka" }"#).wipe.as_deref(), Some("polka"));
        for source in [r#"{ name: "w" engine: "screen" }"#, r#"{ name: "w" engine: "screen" wipe: "" }"#, r#"{ name: "w" engine: "screen" wipe: "  " }"#] {
            let doc = parse(source);
            assert_eq!(doc.wipe, None, "{source}");
            assert!(doc.warnings.is_empty(), "{source}: {:?}", doc.warnings);
        }
        let doc = parse(r#"{ name: "w" engine: "screen" wipe: 3 }"#);
        assert_eq!(doc.wipe, None);
        assert!(doc.warnings.iter().any(|w| w.starts_with("wipe:")), "{:?}", doc.warnings);
    }

    /// A document reads a host's wipe with a `wipe:` line of any kind (an
    /// empty name too) or `wipe_input:` other than 0, and every bundled
    /// document says so exactly where the console's text scan does
    /// (`seed::source_reads_wipe`), so a deck's wipe row and the view agree:
    /// 191, 645 and 723 read one, the time ring's 720-722 (the slot, no
    /// line) not.
    #[test]
    fn a_document_reads_a_wipe_by_its_wipe_line_or_its_wipe_input() {
        for (source, reads) in [
            (r#"{ name: "w" engine: "screen" }"#, false),
            (r#"{ name: "w" engine: "screen" wipe: "" }"#, true),
            (r#"{ name: "w" engine: "screen" wipe: "polka" }"#, true),
            (r#"{ name: "w" engine: "screen" wipe_input: 1 }"#, true),
            (r#"{ name: "w" engine: "screen" wipe_input: true }"#, true),
            (r#"{ name: "w" engine: "screen" wipe_input: 0 }"#, false),
        ] {
            assert_eq!(parse(source).reads_wipe, reads, "{source}");
        }
        let mut cx = test_cx();
        let mut readers = Vec::new();
        for (stem, source) in super::super::seed::bundled_presets() {
            let doc = cx.with_vm(|vm| EffectDoc::parse(vm, stem, source)).unwrap_or_else(|e| panic!("{stem}: {e}"));
            assert_eq!(doc.reads_wipe, super::super::seed::source_reads_wipe(source), "{stem}: the parse and the console's scan");
            if doc.reads_wipe {
                readers.push(*stem);
            }
        }
        assert_eq!(readers, ["191_grid_shift", "645_trans_distortion", "723_time_wipe"]);
    }

    #[test]
    fn only_a_screen_document_gets_a_ring() {
        let doc = parse(r#"{ name: "r" engine: "tunnel" time_ring: 4 }"#);
        assert_eq!(doc.time_ring, None);
        assert!(doc.warnings.iter().any(|w| w.contains("time_ring")), "{:?}", doc.warnings);
        let doc = parse(r#"{ name: "r" engine: "screen" time_ring: "4" }"#);
        assert_eq!(doc.time_ring, None);
        assert!(doc.warnings.iter().any(|w| w.contains("time_ring")), "{:?}", doc.warnings);
    }

    /// A ring needs the ring shader to be read, and the ring shader a ring.
    #[test]
    fn a_ring_and_its_shader_go_together() {
        let mut cx = test_cx();
        let hook = "fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return content }";
        let mut doc = |ring: &str, base: &str| {
            test_doc(&mut cx, &format!("{{ name: \"r\" engine: \"screen\" {ring} shader: {base} {{ {hook} }} }}"))
        };
        let both = doc("time_ring: 4", "draw.DrawVjFxScreenRing");
        assert!(both.warnings.is_empty(), "{:?}", both.warnings);
        let unread = doc("time_ring: 4", "draw.DrawVjFxScreen");
        assert!(unread.warnings.iter().any(|w| w.starts_with("time_ring:") && w.contains("DrawVjFxScreenRing")), "{:?}", unread.warnings);
        // A plain hooks object derives from the screen's own shader, which reads no ring.
        let plain = doc("time_ring: 4", "");
        assert!(plain.warnings.iter().any(|w| w.starts_with("time_ring:") && w.contains("DrawVjFxScreenRing")), "{:?}", plain.warnings);
        let ringless = doc("", "draw.DrawVjFxScreenRing");
        assert!(ringless.warnings.iter().any(|w| w.starts_with("shader:") && w.contains("time_ring")), "{:?}", ringless.warnings);
    }

    /// The time documents parse with no warning: each has the ring and its
    /// shader.
    #[test]
    fn the_bundled_time_documents_do_not_warn() {
        let mut cx = test_cx();
        for stem in ["720_time_sweep", "721_time_rings", "722_time_melt", "723_time_wipe"] {
            let (_, source) = super::super::seed::bundled_presets().iter().find(|(s, _)| *s == stem).expect(stem);
            let doc = test_doc(&mut cx, source);
            assert!(doc.warnings.is_empty(), "{stem}: {:?}", doc.warnings);
            assert!(doc.time_ring.is_some(), "{stem}");
        }
    }
}
