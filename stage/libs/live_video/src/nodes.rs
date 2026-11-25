//! The picture node types. A parameter is either authored (a source edit, a
//! new revision: which effect, which blend) or a control endpoint a running
//! plan admits (a number with a range). Frame ports carry `stage.frame`: a
//! main-thread texture that never leaves this owner.

use makepad_flow::document::types::{Carrier, Rate, TypeKey, TypeSchema};
use makepad_flow::document::{EndpointClass, InputDescriptor, ParamDescriptor, ParamType, Registry, TypeDescriptor};
use makepad_flow::engine::providers::ExecutorRegistry;
use makepad_flow::{Literal, Port, PortType};

pub const OWNER: &str = "stage.frame";
/// The shared frame type: registered by `makepad_live_frame`, the one
/// place every frame provider takes it from.
pub use makepad_live_frame::FRAME;
pub const STAT: &str = "stage.frame.stat";

/// The effects a `FrameEffect` takes, with the stage each one configures.
pub const EFFECT_KINDS: &[&str] = &[
    "bloom", "tiltshift", "kaleido", "mirror", "chroma", "pixelate", "swirl", "ripple", "glitch", "posterize", "radial_blur",
];
pub const BLEND_MODES: &[&str] = &["normal", "add", "screen", "multiply", "alpha", "mask"];
/// Layers one `LayerMix` composes.
pub const MAX_LAYERS: u32 = 8;

fn ty(key: &str) -> PortType {
    PortType::Registered(TypeKey::new(key))
}

fn frame_in(name: &str, many: Option<u32>) -> InputDescriptor {
    InputDescriptor {
        name: name.into(), ty: ty(FRAME), many,
        default: if many.is_some() { Literal::Arr(Vec::new()) } else { Literal::Null },
        flexible: false,
    }
}

fn out(name: &str, key: &str) -> Port {
    Port { name: name.into(), ty: ty(key), many: None }
}

fn node(name: &str, doc: &str, params: Vec<ParamDescriptor>, inputs: Vec<InputDescriptor>, outputs: Vec<Port>) -> TypeDescriptor {
    let mut descriptor = TypeDescriptor::provider(name, OWNER, inputs, outputs);
    // Every control and toggle also takes a same-owner frame scalar wire.
    descriptor.params = params.into_iter().map(|param| match param.endpoint {
        Some(EndpointClass::Control | EndpointClass::Toggle) => param.with_signal(PortType::Registered(TypeKey::new(STAT))),
        _ => param,
    }).collect();
    descriptor.doc = doc.into();
    descriptor.face = "LiveFrameFace".into();
    descriptor
}

fn fx_params(default: &str, effect_doc: &str) -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::authored("effect", ParamType::String, Literal::Str(default.into()), effect_doc),
        ParamDescriptor::authored("reload", ParamType::Number, Literal::Num(0.0), "Moved by the host when the effect's livecoded document is saved again: a new value builds the effect afresh."),
        ParamDescriptor::control("p1", -1.0, -1.0, 1.0, "The effect's first dial, 0..1. Below 0 leaves the value the effect document gives it."),
        ParamDescriptor::control("p2", -1.0, -1.0, 1.0, "The effect's second dial, 0..1. Below 0 leaves the document's value."),
        ParamDescriptor::control("p3", -1.0, -1.0, 1.0, "The effect's third dial, 0..1. Below 0 leaves the document's value."),
        ParamDescriptor::control("p4", -1.0, -1.0, 1.0, "The effect's fourth dial, 0..1. Below 0 leaves the document's value."),
        ParamDescriptor::control("speed", 1.0, 0.0, 4.0, "How fast the effect's own clock runs."),
        ParamDescriptor::control("bpm", 120.0, 40.0, 240.0, "The tempo the effect's beat signals follow."),
        ParamDescriptor::control("beat", -1.0, -1.0, 1.0, "How hard the beat drives a kinetic type effect (its BEAT dial), 0..1: 0 no ticks or hits on the beat, 1 the full beat. Below 0 leaves the effect's own default, a light touch."),
    ]
}

/// Register the frame types and nodes, and name `stage.frame` a live owner
/// so a run knows its nodes are not jobs.
pub fn register(registry: &mut Registry, executors: &mut ExecutorRegistry) -> Result<(), String> {
    let schema = |key: &str, carrier, rate, doc: &str| TypeSchema {
        key: TypeKey::new(key), schema_rev: 1, carrier, rate, local_only: true,
        serial: None, audio_lowering: None, doc: doc.into(),
    };
    makepad_live_frame::register_frame_type(registry)?;
    registry
        .register_type(schema(STAT, Carrier::Control, Rate::Control, "A number the frame renderer publishes: frames per second, milliseconds, seconds of a clip."))
        .map_err(|error| error.to_string())?;
    let size = |name: &str, default: f64, max: f64, doc: &str| ParamDescriptor {
        range: Some((64.0, max, Some(1.0))),
        ..ParamDescriptor::authored(name, ParamType::Number, Literal::Num(default), doc)
    };
    let trigger = |name: &str, doc: &str| ParamDescriptor {
        name: name.into(), expected: ParamType::Literal, default: Literal::Null,
        doc: Some(doc.into()), range: None, endpoint: Some(EndpointClass::Trigger), signal: None,
    };
    let descriptors = [
        node(
            "FxSource",
            "A procedural effect from the bundled effect library, drawn every frame. `effect` names the preset; its geometry is built once, off the drawing thread, and animated by its shaders. Empty `effect` draws nothing: the output is black and no unit is allocated.",
            fx_params("09_synthwave", "The bundled effect preset to run, by name. Changing it is an edit: the new effect is prepared while the old picture keeps running."),
            vec![],
            vec![out("frame", FRAME)],
        ),
        node(
            "FxEffect",
            "A bundled effect preset over an incoming picture, supplied as the preset's first texture input. Empty `effect` passes the picture through without rendering. Non-empty presets use the same live admission and budgets as FxSource. Takes a plain picture: compose a FrameLayer in a LayerMix first. Dials and clock controls remain addressable while bypassed but do not change the picture.",
            fx_params("", "The bundled effect preset to apply, by name; an empty string bypasses it. Choose a transform preset to process the input picture. Changing the preset is an edit: the old picture keeps running until the replacement is ready."),
            vec![frame_in("frame", None)],
            vec![out("frame", FRAME)],
        ),
        node(
            "FileVideo",
            "Plays one silent video file the application loads through its `source` command, at a variable speed, with a loop and a cue point. The picture is the last decoded frame, at the file's own size, until the next one is due. The file remains silent. Beat loops follow explicitly supplied accepted audio-clock snapshots; a stopped or stale clock holds the playhead.",
            vec![
                ParamDescriptor::toggle("play", false, "Whether the clip advances. Pausing holds the picture."),
                ParamDescriptor::control("speed", 1.0, 0.25, 4.0, "Playback speed."),
                ParamDescriptor::control("loop_in", 0.0, 0.0, 36000.0, "Loop start in seconds of the clip."),
                ParamDescriptor::control("loop_out", 0.0, 0.0, 36000.0, "Loop end in seconds; at or before the start means the end of the clip."),
                ParamDescriptor::toggle("loop_enabled", false, "Whether the clip loops between `loop_in` and `loop_out`."),
                ParamDescriptor::toggle("reverse", false, "Reverse travel without moving the playhead; independent of loop shape."),
                ParamDescriptor::toggle("bounce", false, "Reflect at loop boundaries instead of wrapping; each leg retains overshoot."),
                ParamDescriptor::control("loop_beats", 0.0, 0.0, 64.0, "Beats per loop leg; zero uses free-running speed. Missing or stale audio clock holds beat loops."),
                ParamDescriptor::control("cue_at", 0.0, 0.0, 36000.0, "Where `cue` jumps to, in seconds."),
                trigger("cue", "Jump to `cue_at`: an ordered pulse. Several while the player is busy become one jump to the latest point."),
                trigger("transport", "Atomic, source-sequence-checked VideoTransportCommand: mode, trim range, seek, or accepted musical clock."),
                trigger("source", "The file: an owner command (`VideoCommand`) from the application, never a source edit."),
            ],
            vec![],
            vec![out("frame", FRAME), out("position", STAT), out("duration", STAT), out("range_start", STAT), out("range_end", STAT), out("direction", STAT), out("clock_stale", STAT)],
        ),
        node(
            "FrameEffect",
            "One full-frame effect stage over a picture: a glow, a tilt-shift or a warp. `effect` picks the stage; `amount` is its main parameter.",
            vec![
                ParamDescriptor::authored("effect", ParamType::String, Literal::Str("bloom".into()), "bloom, tiltshift, kaleido, mirror, chroma, pixelate, swirl, ripple, glitch, posterize or radial_blur."),
                ParamDescriptor::control("amount", 0.5, 0.0, 1.0, "How strongly the stage applies."),
            ],
            vec![frame_in("frame", None)],
            vec![out("frame", FRAME)],
        ),
        node(
            "FrameLayer",
            "Says how a picture layers when a LayerMix composes it: how opaque it is and how it blends with what is under it.",
            vec![
                ParamDescriptor::authored("blend", ParamType::String, Literal::Str("normal".into()), "normal, add, screen, multiply, alpha (the key colour becomes see-through, the rest lies over what is under it) or mask (what is under it shows only where the picture differs from the key colour)."),
                ParamDescriptor::control("opacity", 1.0, 0.0, 1.0, "How much of the layer shows."),
                ParamDescriptor::control("key_r", 0.0, 0.0, 1.0, "Alpha and mask: the red of the key colour (the layer's ground)."),
                ParamDescriptor::control("key_g", 0.0, 0.0, 1.0, "Alpha and mask: the green of the key colour."),
                ParamDescriptor::control("key_b", 0.0, 0.0, 1.0, "Alpha and mask: the blue of the key colour."),
            ],
            vec![frame_in("frame", None)],
            vec![out("frame", FRAME)],
        ),
        node(
            "LayerMix",
            "Composes an ordered list of pictures over black, the first entry at the bottom. Wire as many as the bound allows; the order is the order of the entries.",
            vec![
                size("width", 1280.0, 3840.0, "Width of every picture of this graph, in pixels (the shorter side at most 2160)."),
                size("height", 720.0, 3840.0, "Height of every picture of this graph, in pixels (the shorter side at most 2160)."),
            ],
            vec![frame_in("layers", Some(MAX_LAYERS))],
            vec![out("frame", FRAME)],
        ),
        node(
            "FrameTransition",
            "A transition between two pictures. Empty `effect` is a straight dissolve; a bundled transition preset receives both pictures or their premix as its engine requires. `mix` 0 and 1 show the original inputs, and disabling the effect restores the dissolve. Takes plain pictures: compose FrameLayers in a LayerMix first. Sets the picture size like a LayerMix.",
            vec![
                size("width", 1280.0, 3840.0, "Width of every picture of this graph, in pixels (the shorter side at most 2160)."),
                size("height", 720.0, 3840.0, "Height of every picture of this graph, in pixels (the shorter side at most 2160)."),
                ParamDescriptor::control("mix", 0.0, 0.0, 1.0, "The crossfader: 0 is all `a`, 1 is all `b`."),
                ParamDescriptor::authored("effect", ParamType::String, Literal::Str(String::new()), "The bundled transition preset; empty keeps the plain dissolve. A change is prepared before replacing the running transition."),
                ParamDescriptor::toggle("enabled", true, "Apply the selected transition. Off keeps the ordinary dissolve and preserves its settings."),
                ParamDescriptor::control("p1", -1.0, -1.0, 1.0, "The transition's first dial, 0..1. Below 0 keeps the document's value."),
                ParamDescriptor::control("p2", -1.0, -1.0, 1.0, "The transition's second dial, 0..1. Below 0 keeps the document's value."),
                ParamDescriptor::control("p3", -1.0, -1.0, 1.0, "The transition's third dial, 0..1. Below 0 keeps the document's value. Its fourth parameter is driven by the crossfader."),
                ParamDescriptor::control("speed", 1.0, 0.0, 4.0, "How fast the transition's clock runs."),
                ParamDescriptor::control("bpm", 120.0, 40.0, 240.0, "The tempo the transition's beat signals follow."),
            ],
            vec![frame_in("a", None), frame_in("b", None)],
            vec![out("frame", FRAME)],
        ),
        node(
            "FrameOutput",
            "Names a picture as an output of the flow: what an app surface shows. It publishes how fast and at what cost the graph draws.",
            vec![],
            vec![frame_in("frame", None)],
            vec![out("frame", FRAME), out("fps", STAT), out("ms", STAT)],
        ),
    ];
    for descriptor in descriptors {
        registry.register(descriptor).map_err(|error| error.to_string())?;
    }
    executors.register_live(OWNER)
}
