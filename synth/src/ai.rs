//! The AI: Synth's tools on the chat's bus. The chat (`makepad_app_aichat`'s
//! `AiChatPanel`, the column on the right) runs the model the person picked:
//! the hub's local model, their own Claude Code or Codex, or the Claude API.
//! This module opens an in-process service (`synth`) on that panel's
//! registry: the score's tools (`desk/run.rs`) and the batch's. It keeps the chat told what is on screen
//! (the score, where it plays, the voice the person is on) and offers the
//! page's suggestions as chips.

use crate::desk::run::{Answer, ReplyEvaluation};
use crate::desk::Desk;
use makepad_ai_services::engine::ModelAudio;
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{CardLayout, Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult, MAX_RESULT_IMAGE_BYTES, MAX_RESULT_WIRE_BYTES};
use makepad_ai_services::{Attachment, Suggestion, Target};
use makepad_app_aichat::AiChatPanel;
use makepad_score_live::{NoSamples, PrepareControl, RenderOpts};
use makepad_strict_json::{self as json, Value as Json};
use makepad_widgets::ai_slot::AiSlotRequests;
use makepad_widgets::*;

/// The service's id on the chat's bus.
pub const SERVICE: &str = "synth";

fn brief() -> String {
    "Makepad Synth: live-coded music. A score is a document the app plays; the person hears it while you edit it; each change plays as soon as it loads, and the last good score keeps playing while an edit evaluates. Work only through the tools. \
First call score_guide once (its sections, such as piano or composing, one at a time when you need them) and read the score with score_read, then build a piece in small steps, a part per tool call (a fugue: subject, answer, then each episode), never planning all of it before the first call. Make focused changes with score_patch (exact old text, new text: small, source-preserving) or score_write (a rewrite), and check each change with score_listen. The shared tool guide assumes text-only listening. In this chat, listen to the attached clip when present for groove, tone, melody and mix balance. Check the spectrogram when available and read the levels, band balance, onset grid and notes. Fix what is off. \
Check the result with score_check, and when a piece you were asked for is done, start it with score_play so the person hears it. Keep what the person did not ask to change. Answer in one or two short sentences, in plain words a musician uses; never paste source into your reply. \
The score has one editor panel (a synthesiser UI written into the score): to change it, read score_panel_guide and score_editor_paths, write it with score_editor_write, and check it with score_panel_status; score_editor_make makes the instruments' tweaks at once. \
To write several songs, learn from the ratings, render to audio or start a new score, call score_batch, score_learn, score_render or score_new: the person gets a settings card first. The batch's songs show beside the code, where the person rates them (score_rate also rates); score_batch_status follows a batch and score_batch_stop ends it. \
The song library (songs the person installed in Resources) is searched with midi_lookup and read with midi_transcribe (score_text reads the open score the same way, to compare); midi_open opens a song as the score. The songs are their owners' works: learn from them, never copy a melody into a new song."
        .to_string()
}

const NO_ARGS: &str = r#"{"type": "object", "properties": {}}"#;
const BASE: &str = r#""base_revision": {"type": "integer", "description": "the revision your edit was made from (refused when the score changed since)"}"#;

/// Every tool of the service.
pub fn manifest() -> ServiceManifest {
    let t = |name: &str, description: &str, parameters: &str, risk: Risk| ToolDef::new(name, description, parameters, risk);
    let mut m = ServiceManifest::new(SERVICE, "Synth", brief());
    // The Score library's own tools, as every app lists them.
    for def in makepad_score_live::tools::TOOLS {
        m = m.with_tool(t(def.api_name, def.description, def.input, Risk::Read));
    }
    m = m.with_tool(t("score_panel_guide", "How to write the score's editor panel: the scene API, the panel widgets and the synth widgets.", NO_ARGS, Risk::Read))
        .with_tool(t("score_read", "The open score: its revision, title, tempo, nodes, loops, sections, arrangement and problems, and its source (unless with_source is false).",
            r#"{"type": "object", "properties": {"with_source": {"type": "boolean", "description": "include the source (default true)"}}}"#, Risk::Read))
        .with_tool(t("score_write", "Replace the whole score (checked first: a score that does not load changes nothing). One undo step. Returns the new revision and the changed lines.",
            &format!(r#"{{"type": "object", "properties": {{"source": {{"type": "string", "minLength": 1, "description": "the whole score"}}, {BASE}}}, "required": ["source"]}}"#), Risk::Act))
        .with_tool(t("score_patch", "Change the score in place: each edit's `old` is exact text that occurs once in the score, `new` replaces it (checked first: a score that does not load changes nothing). One undo step. Returns the new revision and the changed lines.",
            &format!(r#"{{"type": "object", "properties": {{"edits": {{"type": "array", "minItems": 1, "items": {{"type": "object", "properties": {{"old": {{"type": "string", "minLength": 1, "description": "exact text, once in the score"}}, "new": {{"type": "string", "description": "what it becomes"}}}}, "required": ["old", "new"]}}, "description": "the edits, in order"}}, {BASE}}}, "required": ["edits"]}}"#), Risk::Act))
        .with_tool(t("score_new", "Open a new score from a template (ambient, techno, chiptune, generative, vj_sync, blank), optionally at a tempo and with a label. The previous score keeps its draft. Start here, then read the source and rewrite it to the brief.",
            r#"{"type": "object", "properties": {"template": {"type": "string", "enum": ["ambient", "techno", "chiptune", "generative", "vj_sync", "blank"], "description": "the starting point"}, "bpm": {"type": "number", "minimum": 20, "maximum": 400, "description": "tempo"}, "label": {"type": "string", "description": "the score's name"}}}"#, Risk::Request)
            .with_layout(CardLayout::new("New score", "Make it").field("template", "Starting point").field("bpm", "Tempo (bpm)").field("label", "Name")))
        .with_tool(t("score_play", "Start or stop the open score, optionally from a bar or a section.",
            r#"{"type": "object", "properties": {"play": {"type": "boolean", "description": "true starts, false stops"}, "bar": {"type": "integer", "minimum": 0, "description": "start from this bar (0 is the first)"}, "section": {"type": "string", "description": "start from this section"}}, "required": ["play"]}"#, Risk::Act))
        .with_tool(t("score_rewind", "Start the open score over from scratch at its first beat, as the transport's Rewind button: every voice and effect tail cut, params as written. Playing, it goes on from the top; stopped, it stays stopped at the top.", NO_ARGS, Risk::Act))
        .with_tool(t("score_status","What is playing now: bar and beat, tempo, section, each loop's cycle, length and its runtime error if any, params, the levels of every loop (peak and RMS in dBFS) and the master, events that came late.", NO_ARGS, Risk::Read))
        .with_tool(t("score_set", "Perform the playing score: set a param (`param` and `value`), jump to a `section` on the next bar, or `trigger` a Stinger. Not written into the source.",
            r#"{"type": "object", "properties": {"param": {"type": "string", "description": "a Clock param"}, "value": {"type": "number", "description": "its value"}, "section": {"type": "string", "description": "a section to go to"}, "trigger": {"type": "string", "description": "a Stinger to play"}}}"#, Risk::Act))
        .with_tool(t("score_render", "Render the open score to a WAV file (48 kHz, 16-bit stereo): the arrangement's length plus its tail, or `seconds`; into `path`, else the renders folder. Returns the file and its timing: bpm, beats_per_bar, seconds and the sections with their start and end.",
            r#"{"type": "object", "properties": {"seconds": {"type": "number", "minimum": 0.5, "maximum": 1200, "description": "length (default: the arrangement)"}, "seed": {"type": "integer", "minimum": 0, "description": "replace the score's seed"}, "path": {"type": "string", "description": "the WAV file to write"}}}"#, Risk::Request)
            .with_layout(CardLayout::new("Render to audio", "Render").field("seconds", "Length (seconds)").field("seed", "Seed").field("path", "File")))
        .with_tool(t("score_save", "Save the open score into the library: its file, or a new file named `name` (Save as).",
            r#"{"type": "object", "properties": {"name": {"type": "string", "description": "save as a new score of this name"}}}"#, Risk::Act))
        .with_tool(t("score_library", "The library's scores (newest first): each one's title and name, for score_open.", NO_ARGS, Risk::Read))
        .with_tool(t("score_open", "Open a score of the library by its name (score_library): it becomes the open one.",
            r#"{"type": "object", "properties": {"name": {"type": "string", "minLength": 1, "description": "the score's name"}}, "required": ["name"]}"#, Risk::Act))
        .with_tool(t("score_editor_make", "Make the score's editor panel's instrument tweaks at once, in parts (one short conversation per part), written into the score as one `let editor_panel`. Answers at once; score_panel_status shows when it is mounted.", NO_ARGS, Risk::Act))
        .with_tool(t("score_editor_write", "Install the score's editor panel from code: the whole `let editor_panel = fn() { View{…} }` (replacing the one there, or before `Score{`), one undo step. Its widgets bind the score's paths (score_editor_paths); the synth widgets bind nodes by name.",
            r#"{"type": "object", "properties": {"code": {"type": "string", "minLength": 1, "description": "the whole let editor_panel"}}, "required": ["code"]}"#, Risk::Act))
        .with_tool(t("score_editor_paths", "Every path of the open score an editor panel can bind, a line each: `path (kind live|on release range) = value`. live: the playing sound takes it while a control moves (no reload); on release: heard when written.", NO_ARGS, Risk::Read))
        .with_tool(t("score_panel_drive", "Play a control of the score's editor panel as a hand would: hold `path` at each of `values` in turn (one per frame, heard live where the listing says live, nothing written), then let go (the last value written into the source, one undo step) unless `hold` is true.",
            r#"{"type": "object", "properties": {"path": {"type": "string", "minLength": 1, "description": "a path, e.g. mono.cutoff"}, "values": {"type": "array", "items": {"type": "number"}, "minItems": 1, "description": "the values in order"}, "hold": {"type": "boolean", "description": "keep holding after the last value (default false: release)"}}, "required": ["path", "values"]}"#, Risk::Act))
        .with_tool(t("score_panel_status", "The score's editor panel now: mounted or not, the paths it binds, the values a gesture holds, the live settings the playing loops hold, the scores sent to the player, each held step's time to land, the node the person last pointed at.", NO_ARGS, Risk::Read))
        .with_tool(t("score_generate", "Run a code generator on a loop of the open score: `arp` (root, chord, pattern up/down/updown/downup/random/chord, rate, octaves, gate, swing, repeats, curve, beats, seed), `chords` (root, scale, degrees \"1 5 6 4\", size, voicing close/open/drop2/spread, inversion, rhythm whole/half/stabs/pulse, bars, curve), `euclid` (hits, steps, rotate, rate, repeats, curve), `transpose` (semitones, octaves), `scale` (root, scale), `density` (amount, seed), `velocity` (curve, amount, seed), `humanize` (time, vel), `swing` (amount), `groove` (template mpc_54/mpc_58/mpc_62/dilla/laid_back/bossa/dnb_shuffle/house_swing, amount, accent, seed; once per loop), `bass` (root, scale, degrees, style offbeat/rolling/octave/syncopated/sub_glide/funk, bars, seed), `fill` (style snare_roll/tom_cascade/kick_drop/ghost_turnaround/amen_chop, bars, intensity, seed), `hook` (root, scale, degrees, bars 4/8, motif_bars, density, contour arch/rise/fall/call_response, seed). `chords` also takes voice_lead on/off (on) and the rhythms syncopated/broken/pads. Deterministic. Without `write` it renders the loop alone (two bars) to hear; with `write` the loop's code is rewritten, one undo step.",
            r#"{"type": "object", "properties": {"node": {"type": "string", "minLength": 1, "description": "the Loop"}, "generator": {"type": "string", "enum": ["arp", "chords", "euclid", "transpose", "scale", "density", "velocity", "humanize", "swing", "groove", "bass", "fill", "hook"], "description": "which"}, "choices": {"type": "object", "additionalProperties": true, "properties": {}, "description": "its choices by name, e.g. {root: \"a2\", pattern: \"updown\", rate: 4}"}, "write": {"type": "boolean", "description": "write it (default: only hear it)"}}, "required": ["node", "generator"]}"#, Risk::Act))
        .with_tool(t("score_vary", "Melody variants of a voice (a loop): `action` make (a procedural `kind`: variations, syncopated, simpler, darker, answer, reharmonise, busier, humanise, invert, octave_lift, call_response, seeded; or an `ask` in words, written by the model; `n` of them; `bars` [from, to] to change only those, from 1), audition (`card`, 0 the original: the song plays it in place of the written part; no `card`: stop), keep, apply (`card`: the voice plays it, one undo step), merge (`picks`: a card per bar), clear. score_vary_status lists the cards.",
            r#"{"type": "object", "properties": {"voice": {"type": "string", "minLength": 1, "description": "the loop"}, "action": {"type": "string", "enum": ["make", "audition", "keep", "apply", "merge", "clear"], "description": "what to do (default make)"}, "kind": {"type": "string", "description": "a procedural variant"}, "ask": {"type": "string", "description": "a variant in words, for the model"}, "n": {"type": "integer", "minimum": 1, "maximum": 8, "description": "how many"}, "bars": {"type": "array", "items": {"type": "integer", "description": "a bar, from 1"}, "description": "[from, to]: only these bars change"}, "card": {"type": "integer", "minimum": 0, "description": "a card (0 the original)"}, "picks": {"type": "array", "items": {"type": "integer", "description": "a card"}, "description": "per bar, the card it takes"}}, "required": ["voice"]}"#, Risk::Act))
        .with_tool(t("score_vary_status", "A voice's variant cards (label, kept, its notes as written), what is being made, the region, the card playing, whether the song plays a card in place, the notes the song plays for the voice now and whether they are the playing card's; with `with_source`, the whole score the song plays now.",
            r#"{"type": "object", "properties": {"voice": {"type": "string", "minLength": 1, "description": "the loop"}, "with_source": {"type": "boolean", "description": "include the score the song plays now"}}, "required": ["voice"]}"#, Risk::Read))
        .with_tool(t("score_batch", "Write and render several different songs at once from one prompt (the BATCH pane): a director plans the songs, a composer writes each as a whole score and renders it with its scorecard, so the first can be heard while the rest come. `markers` are style words (genre, mood, energy, sound, vocals, tempo). Returns at once with the batch id; follow it with score_batch_status.",
            r#"{"type": "object", "properties": {"prompt": {"type": "string", "minLength": 1, "description": "what the songs are about"}, "markers": {"type": "array", "items": {"type": "string", "description": "a style marker"}, "description": "style markers, e.g. synthwave, melancholic"}, "seconds": {"type": "integer", "enum": [15, 30, 60, 120], "description": "about how long each song runs (default 30)"}, "count": {"type": "integer", "minimum": 1, "maximum": 10, "description": "how many songs (default 5)"}}, "required": ["prompt"]}"#, Risk::Request)
            .with_layout(CardLayout::new("Write a batch of songs", "Write them").field("prompt", "What the songs are about").field("markers", "Style markers").field("seconds", "Length (seconds)").field("count", "Songs")))
        .with_tool(t("score_batch_status", "The newest batch of songs: its prompt and markers, whether it is still being written or the model is learning, and for each song its state, title, idea, length, scorecard total, the aspect ratings given and the comment.", NO_ARGS, Risk::Read))
        .with_tool(t("score_rate", "Rate a song of the newest batch: per aspect (structure, instruments, melody, drums, bass, harmony, mix) liked, disliked or clear, and/or a `comment`. The ratings are kept with the batch for score_learn.",
            r#"{"type": "object", "properties": {"song": {"type": "integer", "minimum": 1, "description": "the song's number in the batch"}, "structure": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the structure"}, "instruments": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the instruments"}, "melody": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the melody"}, "drums": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the drums"}, "bass": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the bass"}, "harmony": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the harmony"}, "mix": {"type": "string", "enum": ["liked", "disliked", "clear"], "description": "the mix"}, "comment": {"type": "string", "description": "what you thought of it"}}, "required": ["song"]}"#, Risk::Act))
        .with_tool(t("score_learn", "Learn from the newest batch's ratings: the model works out why songs were liked or disliked and rewrites the learned rules the next batch reads. Needs at least one rating or comment. Returns at once; score_batch_status shows `learning` until done.", NO_ARGS, Risk::Request)
            .with_layout(CardLayout::new("Learn from the ratings", "Learn")))
        .with_tool(t("score_batch_stop", "Stop writing the newest batch (the songs that finished stay) or stop the model learning from its ratings.", NO_ARGS, Risk::Act));
    // The song library's tools.
    for (name, description, input) in crate::song_library::tool_defs() {
        let risk = match name {
            "midi_open" => Risk::Act,
            "song_download" => Risk::Request,
            _ => Risk::Read,
        };
        m = m.with_tool(t(name, description, input, risk));
    }
    m
}

/// The page's chips: each opens a tool as a settings card.
fn suggestions(markers: Vec<String>, rated: bool, busy: bool) -> Vec<Suggestion> {
    let chip = |label: &str, tool: &str, prefill: Json| Suggestion { label: label.to_string(), app: SERVICE.to_string(), tool: tool.to_string(), prefill: prefill.to_json() };
    let mut chips = vec![chip("New score…", "score_new", Json::Obj(Vec::new()))];
    let markers: Vec<Json> = markers.into_iter().map(Json::Str).collect();
    chips.push(chip("Make 5 songs…", "score_batch", json::obj(vec![("markers", Json::Arr(markers)), ("count", Json::Int(5))])));
    if rated {
        chips.push(chip("Learn from my ratings", "score_learn", Json::Obj(Vec::new())));
    }
    if busy {
        chips.push(chip("Stop the batch", "score_batch_stop", Json::Obj(Vec::new())));
    }
    chips.push(chip("Render to audio…", "score_render", Json::Obj(Vec::new())));
    chips
}

struct PendingCall {
    reply: u64,
    /// The render on its way, and the answer waiting for it.
    render: Option<ListenJob>,
    held: Option<Result<Json, String>>,
    // Stop already answered the chat. Still collect the product's terminal result.
    call_id: Option<String>,
    evaluation: Option<ReplyEvaluation>,
    shown: Option<u64>,
}

struct ListenJob {
    job: FrameJob<Option<ListenMedia>>,
    word: PrepareControl,
}

struct ListenMedia {
    image: Option<String>,
    audio: String,
    levels: Json,
}

/// Use the same pre-roll as the meters. Seeking straight to the bar loses
/// sustaining notes, delay tails and any control changes before the window.
fn listen_media(source: &str, args: &Json, control: &PrepareControl) -> Option<ListenMedia> {
    use makepad_midi_library::sound;
    use makepad_score_live::held::{node_field, Held};
    let number = |v: &Json| match v {
        Json::Int(n) => Some(*n as f64),
        Json::F64(n) => Some(*n),
        _ => None,
    };
    let loaded = makepad_score_live::model::load_controlled(source, control).ok()?;
    let (bpb, bpm) = (loaded.doc.beats_per_bar(), loaded.doc.clock.bpm.max(1.0));
    let from = args.get("from_bar").and_then(number).unwrap_or(0.0).clamp(0.0, 10_000.0).floor();
    let bars = args.get("bars").and_then(number).unwrap_or(4.0).clamp(1.0, 64.0).floor();
    let params = match args.get("params") {
        Some(Json::Obj(pairs)) => pairs.iter().filter_map(|(k, v)| Some((k.clone(), number(v)? as f32))).collect(),
        _ => Vec::new(),
    };
    let bar_s = bpb * 60.0 / bpm;
    let held = args.get("held").and_then(Json::as_arr).unwrap_or_default().iter().filter_map(|item| {
        let (node, field) = node_field(item.get("path")?.as_str()?)?;
        let value = |v: &Json| number(v).or_else(|| v.as_str()?.trim().parse().ok());
        Some(Held {
            node: node.into(), field: field.into(), value: value(item.get("value")?)? as f32,
            at: item.get("at_bar").and_then(value).unwrap_or(0.0) * bar_s,
        })
    }).collect();
    let seconds_per_beat = 60.0 / bpm;
    let end = (from + bars) * bpb * seconds_per_beat;
    let opts = RenderOpts { seconds: Some(end), params, held, ..RenderOpts::default() };
    let mut mix = makepad_score_live::render::render_loaded(loaded, &opts, &NoSamples, control, &mut |_, _| {}).ok()?;
    let rate = mix.rate as f64;
    let first = (from * bpb * seconds_per_beat * rate) as usize;
    let last = ((end * rate) as usize).min(mix.left.len());
    if first >= last { return None; }
    for channel in [&mut mix.left, &mut mix.right] {
        channel.truncate(last);
        channel.drain(..first);
    }
    for (beat, _) in &mut mix.sections { *beat -= from * bpb; }
    let image = makepad_music_iter::gen::picture_base64(&mix);
    if control.is_cancelled() { return None; }
    // The scorecard's master measurements are for the full-rate window.
    // The tool already reports the corresponding bus levels in loop_mix.
    let meter = sound::loudness::measure(&mix.left, &mix.right, rate);
    let levels = json::obj(vec![
        ("integrated_lufs", Json::F64(meter.lufs)), ("true_peak_dbtp", Json::F64(meter.true_peak)),
        ("loudness_range_lu", Json::F64(meter.lra)),
    ]);
    if control.is_cancelled() { return None; }
    // Base64 expands by 4/3. Leave space for the structured measurements.
    let clip = sound::listen_clip(&mix, first as f64 / rate, MAX_RESULT_WIRE_BYTES * 2 / 3)?;
    let audio = ModelAudio { label: clip.label, wav: clip.wav }.tool_data();
    Some(ListenMedia { image, audio, levels })
}

fn tool_reply(id: &str, mut value: Json, media: Option<ListenMedia>) -> ToolResult {
    let Some(media) = media else { return ToolResult::ok(id, value.to_json(), "done") };
    if let Json::Obj(fields) = &mut value { fields.push(("scorecard_v2".into(), media.levels)); }
    let mut reply = ToolResult::ok(id, value.to_json(), "done");
    reply.images.extend(media.image.filter(|i| i.len() <= MAX_RESULT_IMAGE_BYTES));
    if reply.text.len() + media.audio.len() <= MAX_RESULT_WIRE_BYTES {
        reply.data = media.audio;
    } else {
        reply.note = "Audio omitted. Ask for fewer bars to fit the tool reply.".into();
        log!("score_listen: {}", reply.note);
    }
    reply
}

/// The chat's side of the app.
#[derive(Default)]
pub struct Ai {
    port: Option<AiServicePort>,
    linked: bool,
    pending: Vec<PendingCall>,
    /// What the chat was last told, and the chips last offered.
    context: String,
    chips: String,
}

fn chat_panel(cx: &mut Cx, ui: &WidgetRef) -> WidgetRef {
    ui.widget(cx, ids!(chat_panel))
}

impl Ai {
    fn ensure_port(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        if self.linked {
            return;
        }
        let panel = chat_panel(cx, ui);
        let Some(panel) = panel.borrow::<AiChatPanel>() else { return };
        self.linked = true;
        match AiServicePort::in_process(manifest()) {
            Ok((port, link)) => match panel.registry().register(link, "this window", None) {
                Ok(_) => self.port = Some(port),
                Err(e) => error!("synth ai: the chat would not take the service: {e}"),
            },
            Err(e) => error!("synth ai: manifest refused: {e}"),
        }
    }

    fn reply(&self, call_id: &str, result: Result<Json, String>, tool: &str) {
        let Some(port) = &self.port else { return };
        port.reply(match result {
            Ok(value) => ToolResult::ok(call_id, value.to_json(), tool),
            Err(why) => ToolResult::refused(call_id, why),
        });
    }

    fn call(&mut self, cx: &mut Cx, ui: &WidgetRef, desk: &mut Desk, call: ServiceCall) {
        let args = json::parse(call.args.as_bytes()).unwrap_or(Json::Obj(Vec::new()));
        let answer = if call.tool.starts_with("midi_") || call.tool.starts_with("song_") || call.tool == "score_text" {
            crate::song_library::tool(cx, ui, desk, &call.tool, &args)
        } else {
            desk.tool(cx, ui, &call.tool, &args)
        };
        match answer {
            Answer::Done(result) => self.reply(&call.call_id, result, &call.tool),
            Answer::Later(reply) => {
                let render = (call.tool == "score_listen").then(|| {
                    let source = makepad_score_live::tools::source_of(&args, Some(&desk.source)).ok()?;
                    let word = PrepareControl::default();
                    let (args, control) = (args.clone(), word.clone());
                    let Ok(job) = cx.task_pool().submit_frame_job(Class::Visible, move || listen_media(&source, &args, &control)) else {
                        log!("score_listen: could not schedule the media render");
                        return None;
                    };
                    Some(ListenJob { job, word })
                }).flatten();
                self.pending.push(PendingCall {
                    reply, render, held: None, call_id: Some(call.call_id), evaluation: desk.reply_evaluation(reply), shown: None,
                })
            }
        }
    }

    fn cancel(&mut self, desk: &mut Desk, call_id: &str) {
        if let Some(call) = self.pending.iter_mut().find(|call| call.call_id.as_deref() == Some(call_id)) {
            desk.cancel_reply(call.reply, "the call was cancelled");
            if let Some(render) = call.render.take() {
                render.word.cancel();
                render.job.cancel();
            }
            call.call_id = None;
            call.evaluation = None;
        }
    }

    fn pump_calls(&mut self, desk: &mut Desk, now: Option<f64>) {
        let Some(port) = &self.port else { return };
        self.pending.retain_mut(|call| {
            if let Some(result) = call.held.take().or_else(|| desk.jobs.take(call.reply)) {
                let mut media = None;
                if let Some(mut render) = call.render.take() {
                    let heard = call.call_id.is_some() && matches!(&result, Ok(value) if matches!(value.get("ok"), Some(Json::Bool(true))));
                    match render.job.try_take() {
                        _ if !heard => {
                            render.word.cancel();
                            render.job.cancel();
                        }
                        Some(done) => {
                            media = done.ok().flatten();
                            if media.is_none() { log!("score_listen: the media render was unavailable"); }
                        }
                        None => {
                            (call.render, call.held) = (Some(render), Some(result));
                            return true;
                        }
                    }
                }
                if let Some(id) = &call.call_id {
                    port.reply(match result {
                        Ok(value) => tool_reply(id, value, media),
                        Err(reason) => ToolResult::refused(id, reason),
                    });
                }
                return false;
            }
            if let (Some(now), Some(eval), Some(id)) = (now, &mut call.evaluation, &call.call_id) {
                let seconds = eval.seconds(now);
                if seconds != call.shown {
                    call.shown = seconds;
                    match seconds {
                        Some(n) => port.progress(id, &format!("Evaluating the score… {n} s"), 0),
                        None => port.progress(id, "running", 0),
                    }
                }
            }
            true
        });
    }

    /// Every app event: calls in, finished jobs answered, the chat told
    /// what is on screen.
    pub fn handle_event(&mut self, cx: &mut Cx, ui: &WidgetRef, desk: &mut Desk, event: &Event) {
        self.ensure_port(cx, ui);
        let events = self.port.as_mut().map(|port| port.handle_event(cx, event)).unwrap_or_default();
        for event in events {
            match event {
                PortEvent::Call(call) => self.call(cx, ui, desk, call),
                PortEvent::Cancel { call_id } => self.cancel(desk, &call_id),
                _ => {}
            }
        }
        if !self.pending.is_empty() {
            // Busy desk jobs already request frames. Other events still collect completed replies.
            let now = matches!(event, Event::NextFrame(_)).then(Cx::time_now);
            self.pump_calls(desk, now);
            if self.pending.iter().any(|call| call.held.is_some()) {
                cx.new_next_frame();
            }
        }
        // The bridge's `/ai` routes reach this one panel. The window's F10
        // overlay is never opened: a second engine on the process's registry
        // would take this panel's tool results.
        let requests = cx.global::<AiSlotRequests>();
        requests.open = None;
        let says = std::mem::take(&mut requests.say);
        let answers = std::mem::take(&mut requests.confirm);
        if !says.is_empty() || !answers.is_empty() {
            if let Some(mut panel) = chat_panel(cx, ui).borrow_mut::<AiChatPanel>() {
                for how in answers {
                    panel.answer_cards(cx, &how);
                }
                for line in says {
                    panel.say(cx, line);
                }
            }
        }
        if matches!(event, Event::Timer(_) | Event::Signal | Event::Startup) {
            self.tell(cx, ui, desk);
        }
    }

    /// The chat's context line and chips, when they change; the panel's
    /// asks and the batch's lines into the transcript.
    fn tell(&mut self, cx: &mut Cx, ui: &WidgetRef, desk: &mut Desk) {
        let panel = chat_panel(cx, ui);
        let Some(mut panel) = panel.borrow_mut::<AiChatPanel>() else { return };
        let context = desk.chat_context();
        if context != self.context {
            self.context = context.clone();
            let title = if desk.document.title.is_empty() { "Untitled".to_string() } else { desk.document.title.clone() };
            let attachments = desk.panel.selected.iter().map(|s| Attachment { id: s.clone(), label: s.clone(), kind: "selected".into(), detail: String::new() }).collect();
            panel.set_target(cx, Some(Target { label: title, app: SERVICE.to_string(), context, attachments }));
        }
        let (markers, rated, busy) = desk.batch_chips();
        let chips = suggestions(markers, rated, busy);
        let key: String = chips.iter().map(|c| format!("{}|{}\n", c.tool, c.prefill)).collect();
        if key != self.chips {
            self.chips = key;
            panel.set_suggestions(cx, chips);
        }
        for line in std::mem::take(&mut desk.batch.told) {
            panel.announce(cx, &line);
        }
        for ask in std::mem::take(&mut desk.panel.chat_asks) {
            panel.say(cx, ask);
        }
    }
}

#[cfg(test)]
pub(crate) static TEST_LOG_TAP: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listen_has_audio_a_picture_and_levels_of_its_window() {
        let source = makepad_score_live::templates::template("chiptune").unwrap();
        let args = Json::Obj(vec![("from_bar".into(), Json::Int(4)), ("bars".into(), Json::Int(2))]);
        let media = listen_media(source, &args, &PrepareControl::default()).expect("a render");
        let mut reply = tool_reply("listen", json::obj(vec![("ok", Json::Bool(true))]), Some(media));
        reply.bound();
        assert!(reply.images[0].starts_with("iVBOR") && reply.images[0].len() <= MAX_RESULT_IMAGE_BYTES);
        let audio = json::parse(reply.data.as_bytes()).unwrap();
        assert!(audio.get("audio_url").unwrap().as_str().unwrap().starts_with("data:audio/wav;base64,UklGR"));
        let label = audio.get("label").unwrap().as_str().unwrap();
        assert!(label.contains("24000 Hz stereo") && !label.starts_with("Rendered mix 0.000"), "{label}");
        assert!(reply.text.contains("integrated_lufs") && reply.text.contains("true_peak_dbtp"));
        assert!(!reply.text.contains("base64"));
        let oversized = ListenMedia { image: reply.images.pop(), audio: reply.data, levels: Json::Obj(vec![]) };
        let large = tool_reply("listen", json::obj(vec![("notes", json::s("a".repeat(MAX_RESULT_WIRE_BYTES - 128)))]), Some(oversized));
        assert!(large.data.is_empty() && large.note.contains("fewer bars") && !large.images.is_empty());
        let stopped = PrepareControl::default();
        stopped.cancel();
        assert!(listen_media(source, &args, &stopped).is_none());
    }

    #[test]
    fn a_stopped_chat_evaluation_has_progress_and_one_terminal_answer() {
        use makepad_widgets::makepad_script::makepad_error_log::{set_log_tap, LogLevel};
        use makepad_score_live::{model::read_document_controlled, LoadError, PrepareControl};
        use std::sync::{mpsc::{channel, Sender}, Mutex};
        use std::time::Duration;
        use crate::desk::run::PreparedTool;
        use makepad_ai_services::wire::{EndpointId, HostedDown, ServiceDown, ServiceUp};
        static ENTERED: Mutex<Option<Sender<Sender<()>>>> = Mutex::new(None);
        fn tap(message: &str, _: LogLevel) {
            if !message.contains("held_chat_score_evaluation") { return; }
            let sender = ENTERED.lock().unwrap().take();
            if let Some(sender) = sender {
                let (release, held) = channel();
                if sender.send(release).is_ok() {
                    makepad_widgets::makepad_platform::thread::without_permit(|| held.recv().ok());
                }
            }
        }
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) { set_log_tap(None); ENTERED.lock().unwrap().take(); }
        }
        let _owner = TEST_LOG_TAP.lock().unwrap_or_else(|e| e.into_inner());
        let (entered, entry) = channel();
        *ENTERED.lock().unwrap() = Some(entered);
        set_log_tap(Some(tap));
        let _reset = Reset;
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut desk = Desk::default();
        let word = PrepareControl::default();
        let (done, completed) = channel();
        // Listen uses the jobs list, outside the tool-preparation queue.
        let request = desk.jobs.start_job(&cx, word.clone(), move |worker| async move {
            let source = "use mod.score.*\nmod.std.log(\"held_chat_score_evaluation\")\nlet sum = 0\nfor i in 0..2048 { sum += i }\nScore{}";
            let result = read_document_controlled(source, &worker);
            done.send(matches!(result, Err(LoadError::Cancelled))).unwrap();
            result.map(|_| Json::Null).map_err(|error| error.to_string())
        });
        let other = PrepareControl::default();
        let Answer::Later(independent) = desk.jobs.submit_tool(&cx, "score_text", None, other.clone(),
            |_| async { Ok(PreparedTool::Reply(Json::Null)) }) else { panic!("the independent tool must be admitted") };
        let release = entry.recv_timeout(Duration::from_secs(10)).expect("the score VM reached its log call");
        let (port, link) = AiServicePort::in_process(manifest()).unwrap();
        let ServiceUp::Register { port_tag, .. } = link.up.try_recv().unwrap().msg else { panic!("missing port registration") };
        let endpoint = EndpointId("synth-window".into());
        link.down.send(HostedDown { to: None, msg: ServiceDown::Registered { port_tag, endpoint: endpoint.clone() } }).unwrap();
        let mut ai = Ai { port: Some(port), linked: true, ..Ai::default() };
        for (reply, call) in [(request, "turn"), (independent, "outside")] {
            ai.pending.push(PendingCall { reply, render: None, held: None, call_id: Some(call.into()), evaluation: desk.reply_evaluation(reply), shown: None });
        }
        ai.pump_calls(&mut desk, Some(1.0));
        ai.pump_calls(&mut desk, Some(1.19));
        assert!(link.up.try_iter().all(|event| !matches!(event.msg, ServiceUp::Progress { .. })), "short evaluations stay quiet");
        ai.pump_calls(&mut desk, Some(4.1));
        ai.pump_calls(&mut desk, Some(4.2));
        let notes: Vec<_> = link.up.try_iter().filter_map(|event| match event.msg {
            ServiceUp::Progress { call_id, note, .. } => Some((call_id, note)), _ => None,
        }).collect();
        assert_eq!(notes, [("turn".into(), "Evaluating the score… 3 s".into())], "only a change in shown seconds goes to the port");
        link.down.send(HostedDown { to: Some(endpoint), msg: ServiceDown::Cancel { call_id: "turn".into() } }).unwrap();
        ai.handle_event(&mut cx, &WidgetRef::default(), &mut desk, &Event::Signal);
        assert!(word.is_cancelled(), "Stop reaches the held call's VM word");
        assert!(!other.is_cancelled(), "the independent reply keeps its own word");
        release.send(()).unwrap();
        assert!(completed.recv_timeout(Duration::from_secs(10)).unwrap(), "the held VM returns Cancelled");
        ai.pump_calls(&mut desk, None);
        assert!(desk.jobs.take(request).is_none(), "the product's cancellation was consumed");
        assert!(link.up.try_iter().all(|event| !matches!(event.msg, ServiceUp::Result(_))), "Stop already answered the chat");
        assert_eq!(ai.pending.len(), 1, "only the independent call stays pending");
        assert_eq!(ai.pending[0].reply, independent);
    }
}
