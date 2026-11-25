//! A kit's per-frame records from the document's own Splash function.
//!
//! A kit declares what it wants:
//!
//! ```text
//! script: {
//!     call: "frame"            // the document's `frame: fn(fx) { return [..] }`
//!     buffer: "spawns"         // the kernels read `spawns: input(f32)` and `spawns_count`
//!     max: 64                  // records a frame (the rest are dropped)
//!     live: {emitters: "live"} // fx.emitters = word 0 of the kernels' buffer `live`
//!     fields: {                // one record a returned object, in this order
//!         kind: {burst: 0 jet: 1}   // a word: 1 float (an unknown word is the first)
//!         slot: -1                  // a number: 1 float, its default
//!         pos: vec3(0, 0, 0)        // 3 floats
//!         color: #ffcc66            // 4 floats (linear colour as written)
//!     }
//! }
//! ```
//!
//! Each frame the host calls the function with the `fx` snapshot (every
//! signal by name, `time`, the resolved dials `p0..p11`, and the `live`
//! counts), bounded by an instruction budget, and hands the packed records
//! to the kit's kernels ([`KitEngine::set_input`]). What the kernels make
//! of them (emitter slots, spawns, cues) is the kit's.

use super::engine_kit::KitEngine;
use super::expr::Signals;
use makepad_widgets::makepad_script::numeric::{NumericValue, NumericValueTag};
use makepad_widgets::makepad_script::EvalLimits;
use makepad_widgets::*;

/// Instruction budget for the per-frame call.
pub const CALL_INSTRUCTION_LIMIT: usize = 200_000;

/// What the snapshot `fx` holds: every signal by name.
const FX_SIGNALS: &[(&str, usize)] = &[
    ("time", Signals::TIME),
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
    ("drop", Signals::DROP),
    ("section", Signals::SECTION),
    ("cycle", Signals::CYCLE),
    ("cycle_secs", Signals::CYCLE_SECS),
];

/// One field of a script record: its default, which is also its kind.
#[derive(Clone, Debug)]
pub enum ScriptField {
    Num(f32),
    Vec3(Vec3f),
    Color(Vec4f),
    /// A word: (word, value) pairs; an unknown word is the first value.
    Word(Vec<(String, f32)>),
}

impl ScriptField {
    fn words(&self) -> usize {
        match self {
            ScriptField::Num(_) | ScriptField::Word(_) => 1,
            ScriptField::Vec3(_) => 3,
            ScriptField::Color(_) => 4,
        }
    }
}

/// A kit's `script:` block.
#[derive(Clone, Debug)]
pub struct KitScript {
    pub call: LiveId,
    pub buffer: String,
    pub max: usize,
    pub fields: Vec<(LiveId, ScriptField)>,
    /// (fx key, kernel buffer): word 0 of the buffer read into the snapshot.
    pub live: Vec<(LiveId, String)>,
}

impl KitScript {
    /// Words a record.
    pub fn stride(&self) -> usize {
        self.fields.iter().map(|f| f.1.words()).sum::<usize>().max(1)
    }

    /// Reads a kit's `script:` block (`None` when it has none).
    pub(crate) fn parse(r: &mut super::doc::Reader) -> Result<Option<KitScript>, String> {
        let Some(so) = r.value(live_id!(script)).as_object() else { return Ok(None) };
        let mut s = super::doc::Reader { vm: r.vm, obj: so, warnings: Vec::new() };
        let call = LiveId::from_str(&s.string(live_id!(call)).unwrap_or_else(|| "frame".to_string()));
        let buffer = s.string(live_id!(buffer)).ok_or("script: names its kernel buffer: buffer: \"spawns\"")?;
        let max = s.usize(live_id!(max), 64).clamp(1, 4096);
        let mut live = Vec::new();
        if let Some(lo) = s.value(live_id!(live)).as_object() {
            let mut pairs = Vec::new();
            s.vm.heap().object_map_iter_ordered(lo, |k, v| pairs.push((k, v)));
            for (k, v) in pairs {
                let (Some(key), Some(buf)) = (k.as_id(), s.vm.heap_mut().cast_to_owned_string(v, "kit script live")) else { continue };
                live.push((key, buf));
            }
        }
        let mut fields = Vec::new();
        let fo = s.value(live_id!(fields)).as_object().ok_or("script: lists its record's fields: fields: {name: default ..}")?;
        let mut pairs = Vec::new();
        s.vm.heap().object_map_iter_ordered(fo, |k, v| pairs.push((k, v)));
        for (k, v) in pairs {
            let Some(key) = k.as_id() else { continue };
            let field = if let Some(words) = v.as_object() {
                let mut entries = Vec::new();
                s.vm.heap().object_map_iter_ordered(words, |w, n| entries.push((w, n)));
                let pairs: Vec<(String, f32)> = entries
                    .into_iter()
                    .filter_map(|(w, n)| Some((w.as_id()?.as_string(|s| s.unwrap_or_default().to_string()), n.as_number()? as f32)))
                    .collect();
                if pairs.is_empty() {
                    return Err(format!("script field {key}: a word field lists its words: {{word: value ..}}"));
                }
                ScriptField::Word(pairs)
            } else {
                let numeric = NumericValue::from_script_value_heap(s.vm.heap(), v, Default::default());
                match numeric.kind() {
                    NumericValueTag::F64 => { let f = numeric.as_f64().unwrap(); ScriptField::Num(f as f32) },
                    NumericValueTag::Vec3 => { let p = numeric.as_vec3().unwrap(); ScriptField::Vec3(p) },
                    NumericValueTag::Color | NumericValueTag::Vec4 => ScriptField::Color(numeric.as_color().or_else(|| numeric.as_vec4()).unwrap()),
                    _ => return Err(format!("script field {key}: a number, vec3(..), a colour or {{word: value ..}}")),
                }
            };
            fields.push((key, field));
        }
        Ok(Some(KitScript { call, buffer, max, fields, live }))
    }

    /// Packs one returned object into `out` (the fields in order, a
    /// missing or mistyped one at its default).
    fn pack(&self, r: &mut super::doc::Reader, out: &mut Vec<u32>) {
        let mut push = |v: f32| out.push(if v.is_finite() { v } else { 0.0 }.to_bits());
        for (key, field) in &self.fields {
            match field {
                ScriptField::Num(d) => push(r.f32(*key, *d)),
                ScriptField::Vec3(d) => {
                    let p = r.vec3(*key, *d);
                    push(p.x);
                    push(p.y);
                    push(p.z);
                }
                ScriptField::Color(d) => {
                    let c = r.color(*key, *d);
                    push(c.x);
                    push(c.y);
                    push(c.z);
                    push(c.w);
                }
                ScriptField::Word(words) => {
                    let w = r.string(*key).unwrap_or_default();
                    push(words.iter().find(|(n, _)| *n == w).unwrap_or(&words[0]).1);
                }
            }
        }
    }
}

/// What a frame's call left: (records, error, instructions used, ms).
#[derive(Default)]
pub struct CallReport {
    pub records: usize,
    pub error: Option<String>,
    pub instructions: u64,
    pub ms: f32,
}

/// Calls the document's function for the kit's `script:` and hands the
/// packed records to the engine (with `<buffer>_count`).
pub fn run(cx: &mut Cx, script: &KitScript, fn_obj: ScriptObject, sig: &Signals, engine: &mut KitEngine) -> CallReport {
    let t0 = Cx::monotonic_now();
    let live: Vec<(LiveId, f64)> = script.live.iter().map(|(k, b)| (*k, engine.buffer_word(b, 0).unwrap_or(0.0) as f64)).collect();
    let (words, errors, used) = cx.with_vm(|vm| {
        vm.capture_errors();
        let input = vm.heap_mut().new_object();
        for (name, at) in FX_SIGNALS {
            vm.heap_mut().set_value_def(input, LiveId::from_str(name).into(), ScriptValue::from_f64(sig.0[*at] as f64));
        }
        for (key, v) in &live {
            vm.heap_mut().set_value_def(input, (*key).into(), ScriptValue::from_f64(*v));
        }
        let args_obj = vm.heap_mut().new_object();
        vm.heap_mut().set_object_storage_vec2(args_obj);
        vm.heap_mut().vec_push_unchecked(args_obj, NIL, input.into());
        let (ret, _) = vm.eval_bounded(&EvalLimits::DOC_FRAME.with_instructions(CALL_INSTRUCTION_LIMIT as u64), |vm| {
            vm.call_with_args_object_with_me(fn_obj.into(), args_obj, NIL)
        });
        let used = vm.last_limit_consumed();
        let mut words = Vec::new();
        let len = if let Some(a) = ret.as_array() {
            vm.heap().array_len(a)
        } else if let Some(o) = ret.as_object() {
            vm.heap().vec_len(o)
        } else {
            0
        };
        for index in 0..len.min(script.max) {
            let item = if let Some(a) = ret.as_array() {
                vm.heap().array_index(a, index, NoTrap)
            } else if let Some(o) = ret.as_object() {
                vm.heap().vec_value(o, index, NoTrap)
            } else {
                NIL
            };
            let Some(obj) = item.as_object() else { continue };
            let mut r = super::doc::Reader { vm, obj, warnings: Vec::new() };
            script.pack(&mut r, &mut words);
        }
        vm.release_transient(args_obj.into());
        vm.release_transient(input.into());
        (words, vm.take_errors(), used)
    });
    let records = words.len() / script.stride();
    engine.set_param(&format!("{}_count", script.buffer), records as f32);
    engine.set_input(&script.buffer, words);
    CallReport {
        records,
        error: (!errors.is_empty()).then(|| errors.join("; ")),
        instructions: used,
        ms: ((Cx::monotonic_now() - t0).max(0.0) * 1000.0) as f32,
    }
}
