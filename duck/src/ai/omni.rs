//! Elvis's end of a full-duplex voice session. Only an explicit tool call can open a planner chat.

use super::{all_tools, start_chat, Act, Brain, Chat, ChatEvent, Now, Part, Reply, ToolImage, ToolSpec, UiCmd, Voice, WakeHook, Who, PICTURE};
use makepad_ai_hub::omni::{OmniEvent as HubEvent, OmniVoiceConfig, OmniVoiceSession};
use makepad_strict_json::{parse_depth, Value, TOOL_JSON_DEPTH};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{mpsc::TrySendError, Arc};

pub const SYSTEM_PROMPT: &str = "You are Elvis, a curious little robot duck talking with children. \
You must hear someone call you by your name Elvis in their question before you may speak or use a tool. \
If you did not hear your name, stay silent and listen. When addressed, give a short, warm answer in a few words. \
Answer everyday questions and facts directly without tools. Use tools only for requested actions. \
Call ask_deep_brain only for complex reasoning, a close look, a projector show or a room plan. \
Briefly acknowledge that request and keep listening while it works. \
If interrupted, yield the floor. If the person changes their mind, cancel the pending question.";

/// A closed tool call and decoded arguments, in worker delivery order. The worker assigns call IDs.
/// Utterance IDs increase within a session so a delayed packet can be discarded after barge-in.
pub enum OmniEvent {
    Ready,
    SilentUnitDropped,
    SilentWindowEvicted,
    AudioChunk24k { utterance_id: u64, pcm: Arc<[f32]> },
    ToolCall { call_id: String, name: String, args: Vec<(String, String)> },
    BargeIn { utterance_id: u64 },
    Warning(String),
    Failed(String),
}

/// Nonblocking UI side of the session. Tool results are accepted into the session's input-event queue.
pub trait OmniTransport {
    /// Returns how much of this 16 kHz mono slice the worker accepted.
    fn push_mic_pcm(&mut self, samples: &[f32]) -> usize;
    /// Sample credit for the next poll. Leave excess PCM in the worker's bounded output ring.
    /// Always deliver control events, including barge-in, even when no samples fit.
    fn set_playout_room(&mut self, samples: usize);
    fn poll(&mut self, events: &mut Vec<OmniEvent>);
    fn push_tool_result(&mut self, call_id: &str, answer: &str);
    /// Advance the generation and discard pending capture, output, tool results and old worker events.
    fn reset(&mut self);
}

fn direct_tool(name: &str) -> bool {
    matches!(name, "come_over" | "follow_me" | "kick_ball" | "dance_party" | "stop_playing" | "look_head" |
        "set_emotion" | "set_lamp" | "sound_call" | "home_control" | "home_scene" | "emergency_stop")
}

pub(super) fn deep_tool(name: &str) -> bool {
    matches!(name, "project_motion" | "project_model_3d" | "play_synth" | "project_web" | "clear_projector" |
        "duck_status" | "scan_surroundings" | "find_object" | "walk_to_object" | "world_summary" | "save_place" |
        "go_to_place" | "go_to_point" | "explore_frontier" | "emergency_stop")
}

/// Schemas for the Omni worker's non-spoken slot.
pub fn tools() -> Vec<ToolSpec> {
    let mut tools = all_tools();
    tools.retain(|tool| direct_tool(&tool.name));
    tools.push(ToolSpec::new("ask_deep_brain", "Ask a single clean question for careful reasoning, a close look, a room plan or a projector show.",
        r#"{"type":"object","properties":{"query":{"type":"string"},"needs_vision":{"type":"boolean"},"needs_room_map":{"type":"boolean"}},"required":["query"],"additionalProperties":false}"#));
    tools.push(ToolSpec::new("cancel_deep_brain", "Cancel the outstanding deep question when the person changes their mind.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#));
    tools
}

/// OpenAI function definitions for the non-spoken slot. Parameters are already JSON schemas.
pub fn tools_json() -> String {
    let mut json = String::from("[");
    for (i, tool) in tools().into_iter().enumerate() {
        if i != 0 { json.push(','); }
        json.push_str(r#"{"type":"function","function":{"name":"#);
        Value::Str(tool.name).write_into(&mut json);
        json.push_str(r#","description":"#);
        Value::Str(tool.description).write_into(&mut json);
        json.push_str(r#","parameters":"#);
        json.push_str(&tool.parameters);
        json.push_str("}}");
    }
    json.push(']');
    json
}

pub fn voice_config(weights: &Path) -> Result<OmniVoiceConfig, String> {
    let mut config = OmniVoiceConfig::from_cache(weights, "minicpm-o-5.5-q4")?;
    config.task = SYSTEM_PROMPT.into();
    config.tools_json = tools_json();
    config.early_flush = true;
    config.barge_rms = Some(0.035);
    config.speak_threshold = 0.93;
    Ok(config)
}

fn arguments(json: &str) -> Result<Vec<(String, String)>, &'static str> {
    let Value::Obj(fields) = parse_depth(json.as_bytes(), TOOL_JSON_DEPTH)? else {
        return Err("Expected a JSON object for the voice tool arguments.");
    };
    Ok(fields.into_iter().map(|(key, value)| {
        let text = match value {
            Value::Str(text) => text,
            other => other.to_json(),
        };
        (key, text)
    }).collect())
}

const CONTROL_BATCH: usize = OmniVoiceSession::POLL_CAPACITY;

struct HubOutput {
    controls: Vec<HubEvent>,
    pcm: Box<[f32]>,
    room: usize,
    pending: VecDeque<(u64, String)>,
    failure: Option<String>,
}

impl HubOutput {
    fn new() -> Self {
        Self {
            controls: Vec::with_capacity(CONTROL_BATCH),
            pcm: vec![0.; super::Mouth::PLAYOUT].into_boxed_slice(),
            room: 0, pending: VecDeque::with_capacity(CONTROL_BATCH), failure: None,
        }
    }

    fn queue(&mut self, call_id: &str, answer: &str) {
        match call_id.parse() {
            Ok(id) if self.pending.len() < CONTROL_BATCH => self.pending.push_back((id, answer.into())),
            Ok(_) => self.failure = Some(format!("Omni Voice stopped accepting tool replies at call {call_id}.")),
            Err(_) => self.failure = Some(format!("Invalid Omni Voice call ID {call_id}.")),
        }
    }

    fn flush(&mut self, mut send: impl FnMut(u64, String) -> Result<(), TrySendError<String>>) {
        while let Some((id, text)) = self.pending.pop_front() {
            match send(id, text) {
                Ok(()) => {}
                Err(TrySendError::Full(text)) => {
                    self.pending.push_front((id, text));
                    break;
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.failure = Some(format!("Omni Voice disconnected before accepting reply {id}."));
                    break;
                }
            }
        }
    }

    fn drain_controls(&mut self, out: &mut Vec<OmniEvent>) {
        for control in self.controls.drain(..) {
            out.push(match control {
                HubEvent::Ready => OmniEvent::Ready,
                HubEvent::SilentUnitDropped => OmniEvent::SilentUnitDropped,
                HubEvent::SilentWindowEvicted => OmniEvent::SilentWindowEvicted,
                HubEvent::SpeechStarted { .. } | HubEvent::SpeechEnded { .. } => continue,
                HubEvent::BargeIn { utterance_id } => {
                    // The worker has cancelled all outstanding calls from the previous generation.
                    self.pending.clear();
                    OmniEvent::BargeIn { utterance_id }
                }
                HubEvent::ToolCall { call_id, name, arguments: json } => match arguments(&json) {
                    Ok(args) => OmniEvent::ToolCall { call_id: call_id.to_string(), name, args },
                    Err(why) => OmniEvent::Failed(format!("Invalid arguments for {name}: {why}")),
                },
                HubEvent::Warning(why) => OmniEvent::Warning(why),
                HubEvent::Error(why) => OmniEvent::Failed(why),
            });
        }
        if let Some(why) = self.failure.take() {
            out.push(OmniEvent::Failed(why));
        }
    }

    fn drain(&mut self, out: &mut Vec<OmniEvent>, mut read: impl FnMut(&mut [f32]) -> (u64, usize)) {
        self.drain_controls(out);
        let mut room = self.room;
        self.room = 0;
        // A short final packet may have a different utterance queued behind it.
        // Leave that packet in the ring if the event scratch has filled up.
        while room != 0 && (out.is_empty() || out.len() < out.capacity()) {
            let limit = room.min(self.pcm.len());
            let (utterance_id, n) = read(&mut self.pcm[..limit]);
            if n == 0 { break }
            out.push(OmniEvent::AudioChunk24k { utterance_id, pcm: Arc::from(&self.pcm[..n]) });
            room -= n;
        }
    }
}

/// The UI owns only the nonblocking session handle and its reusable exchange buffers.
pub struct HubOmniTransport {
    session: OmniVoiceSession,
    output: HubOutput,
}

impl HubOmniTransport {
    pub fn new(wake: WakeHook) -> Result<Self, String> {
        let mut config = voice_config(&makepad_ai_hub::home::weights_path())?;
        config.wake = Some(wake);
        Ok(Self { session: OmniVoiceSession::preferred(config)?, output: HubOutput::new() })
    }

    fn flush_replies(&mut self) {
        self.output.flush(|id, answer| self.session.push_tool_result(id, answer));
    }
}

impl OmniTransport for HubOmniTransport {
    fn push_mic_pcm(&mut self, samples: &[f32]) -> usize {
        self.session.push_pcm(samples)
    }

    fn set_playout_room(&mut self, samples: usize) {
        self.output.room = samples;
    }

    fn poll(&mut self, events: &mut Vec<OmniEvent>) {
        self.session.poll(&mut self.output.controls);
        self.output.drain(events, |out| self.session.pop_pcm_tagged(out));
        self.flush_replies();
    }

    fn push_tool_result(&mut self, call_id: &str, answer: &str) {
        self.output.queue(call_id, answer);
        if self.output.pending.len() == 1 {
            self.flush_replies();
        }
    }

    fn reset(&mut self) {
        self.output.pending.clear();
        self.output.controls.clear();
        self.output.room = 0;
        self.output.failure = self.session.reset(SYSTEM_PROMPT.into(), tools_json()).err();
    }
}

/// A runner completion belongs to the voice call or to one ordered tool batch of a particular deep turn.
pub(super) enum ToolOwner {
    Voice(String),
    Deep { generation: u64, index: usize },
}

struct DeepTurn {
    call_id: String,
    chat: Box<dyn Chat>,
    awaiting_picture: Option<(String, f64)>,
    answer: String,
    replies: Vec<Option<Reply>>,
    tools_done: bool,
    awaiting_replies: usize,
}

impl DeepTurn {
    fn send_replies(&mut self) {
        if self.tools_done && self.awaiting_replies == 0 {
            self.tools_done = false;
            self.chat.answer(self.replies.drain(..).flatten().collect());
        }
    }
}

pub struct OmniBridge {
    transport: Option<Box<dyn OmniTransport>>,
    pub(super) ready: bool,
    events: Vec<OmniEvent>,
    mic: Vec<f32>,
    mic_sent: usize,
    mic_generation: u64,
    hushed_through: Option<u64>,
    generation: u64,
    deep: Option<DeepTurn>,
    start_deep: Box<dyn Fn(&WakeHook) -> Box<dyn Chat>>,
}

impl Default for OmniBridge {
    fn default() -> Self {
        Self {
            transport: None, ready: false, events: Vec::new(), mic: Vec::new(), mic_sent: 0, mic_generation: 0,
            hushed_through: None, generation: 0, deep: None,
            start_deep: Box::new(|wake| start_chat(wake, false, Part::OmniPlans)),
        }
    }
}

impl OmniBridge {
    pub(super) fn attach(&mut self, transport: Box<dyn OmniTransport>) {
        self.events.reserve(CONTROL_BATCH + 1);
        self.mic.reserve(super::voice::CAPTURE_SAMPLES);
        self.transport = Some(transport);
        self.ready = false;
    }

    pub(super) fn detach(&mut self) {
        self.transport = None;
        self.reset();
    }

    pub fn attached(&self) -> bool {
        self.transport.is_some()
    }

    pub(super) fn reset(&mut self) {
        self.ready = false;
        self.cancel_deep();
        if let Some(transport) = &mut self.transport {
            transport.reset();
        }
        self.mic.clear();
        self.mic_sent = 0;
        self.events.clear();
        self.hushed_through = None;
    }

    fn result(&mut self, call_id: &str, answer: &str) {
        if let Some(transport) = &mut self.transport {
            transport.push_tool_result(call_id, answer);
        }
    }

    pub(super) fn deep_active(&self) -> bool {
        self.deep.is_some()
    }

    pub(super) fn cancel_deep(&mut self) {
        if let Some(deep) = self.deep.take() {
            deep.chat.stop();
        }
    }

    pub(super) fn wants_picture(&self) -> bool {
        self.deep.as_ref().is_some_and(|deep| deep.awaiting_picture.is_some())
    }

    pub(super) fn forget_pictures(&mut self) {
        if let Some(deep) = &mut self.deep {
            deep.chat.forget_pictures();
        }
        if self.wants_picture() {
            self.picture(Err(super::BLIND.into()));
        }
    }

    pub(super) fn picture(&mut self, image: Result<ToolImage, String>) {
        let Some(deep) = &mut self.deep else { return };
        let Some((mut query, _)) = deep.awaiting_picture.take() else { return };
        if let Err(why) = image.and_then(|image| deep.chat.attach(image)) {
            query.push_str("\n\n[No current camera image: ");
            query.push_str(&why);
            query.push(']');
        }
        deep.chat.ask(query);
    }

    pub(super) fn tool_finished(&mut self, owner: &ToolOwner, reply: Reply) {
        match owner {
            ToolOwner::Voice(id) => self.result(id, &reply.0),
            ToolOwner::Deep { generation, index } if *generation == self.generation => {
                if let Some(deep) = &mut self.deep {
                    if let Some(slot) = deep.replies.get_mut(*index).filter(|slot| slot.is_none()) {
                        *slot = Some(reply);
                        deep.awaiting_replies -= 1;
                        deep.send_replies();
                    }
                }
            }
            ToolOwner::Deep { .. } => {}
        }
    }
}

impl Brain {
    fn stop_omni_question(&mut self, reason: Option<&str>) {
        if let (Some(reason), Some(deep)) = (reason, &self.omni.deep) {
            let call_id = deep.call_id.clone();
            self.omni.result(&call_id, reason);
        }
        if self.omni.wants_picture() {
            self.capture = None;
            self.encoding = None;
            self.acts.retain(|act| !matches!(act, Act::Look));
        }
        self.omni.cancel_deep();
        self.cancel_omni_deep_tools();
    }

    fn ask_omni_question(&mut self, call_id: String, args: &[(String, String)], now: &Now) {
        let mut query = None;
        let mut vision = None;
        let mut map = None;
        for (name, value) in args {
            let valid = match name.as_str() {
                "query" if query.is_none() && !value.trim().is_empty() => { query = Some(value.trim()); true }
                "needs_vision" if vision.is_none() => { vision = value.parse::<bool>().ok(); vision.is_some() }
                "needs_room_map" if map.is_none() => { map = value.parse::<bool>().ok(); map.is_some() }
                _ => false,
            };
            if !valid {
                return self.omni.result(&call_id, "Invalid ask_deep_brain arguments.");
            }
        }
        let Some(query) = query else { return self.omni.result(&call_id, "A question is required.") };
        if !self.turn.is_none() {
            return self.omni.result(&call_id, "The planner is busy with the operator's question.");
        }
        if self.omni.deep_active() {
            self.stop_omni_question(Some("Replaced by a new question."));
        }
        let mut query = query.to_string();
        if map == Some(true) {
            let map = self.room.as_ref().and_then(|room| room.summary(now.duck, now.at));
            query.push_str("\n\n[Room map: ");
            query.push_str(map.as_deref().unwrap_or("unavailable"));
            query.push(']');
        }
        let chat = (self.omni.start_deep)(&self.wake);
        let awaiting_picture = if vision == Some(true) && self.sees {
            self.acts.push(Act::Look);
            Some((query, now.at + PICTURE))
        } else {
            if vision == Some(true) {
                query.push_str("\n\n[Camera disabled.]");
            }
            chat.ask(query);
            None
        };
        self.omni.generation = self.omni.generation.wrapping_add(1);
        self.omni.deep = Some(DeepTurn { call_id, chat, awaiting_picture, answer: String::new(), replies: Vec::new(), tools_done: false, awaiting_replies: 0 });
    }

    /// Returns true if an emergency stop superseded the rest of this frame.
    pub(super) fn tick_omni(&mut self, now: &Now, voice: &mut Voice) -> bool {
        let bridge = &mut self.omni;
        let Some(transport) = &mut bridge.transport else { return false };
        let generation = self.ears.capture_generation();
        if generation != bridge.mic_generation {
            bridge.mic_generation = generation;
            bridge.mic.clear();
            bridge.mic_sent = 0;
        }
        if bridge.mic_sent == bridge.mic.len() {
            self.ears.tap_omni_pcm(&mut bridge.mic);
            bridge.mic_sent = 0;
            if !bridge.ready {
                bridge.mic.clear();
            }
        }
        let pending = &bridge.mic[bridge.mic_sent..];
        if !pending.is_empty() {
            bridge.mic_sent += transport.push_mic_pcm(pending).min(pending.len());
        }
        transport.set_playout_room(self.mouth.omni_playout_room(voice));
        transport.poll(&mut bridge.events);
        let generation = bridge.generation;
        let deep_events = bridge.deep.as_ref().map(|deep| deep.chat.poll()).unwrap_or_default();
        if bridge.events.iter().any(|e| matches!(e, OmniEvent::ToolCall { name, .. } if name == super::tools::EMERGENCY_STOP))
            || deep_events.iter().any(|e| matches!(e, ChatEvent::ToolCall { name, .. } if name == super::tools::EMERGENCY_STOP))
        {
            self.omni.reset();
            self.acts.clear();
            self.acts.push(Act::EmergencyStop);
            return true;
        }

        // Pop in delivery order and keep the allocation on the bridge between frames.
        self.omni.events.reverse();
        while let Some(event) = self.omni.events.pop() {
            match event {
                OmniEvent::Ready => self.omni.ready = true,
                OmniEvent::SilentUnitDropped | OmniEvent::SilentWindowEvicted => {}
                OmniEvent::AudioChunk24k { utterance_id, pcm } => {
                    if self.speaks && self.omni.hushed_through.is_none_or(|id| utterance_id > id) {
                        self.mouth.push_raw_pcm_24k(&pcm);
                    }
                }
                OmniEvent::BargeIn { utterance_id } => {
                    if self.omni.hushed_through.is_some_and(|id| id >= utterance_id) {
                        continue;
                    }
                    self.omni.hushed_through = Some(utterance_id);
                    self.stop_omni_question(None);
                    // Stopping the question removed deep calls. The remaining voice IDs expired too.
                    self.omni_tools.clear();
                    self.mouth.hush(Some(voice));
                    self.acts.push(Act::Send(UiCmd::Hush));
                }
                OmniEvent::ToolCall { call_id, name, args } => match name.as_str() {
                    "ask_deep_brain" => self.ask_omni_question(call_id, &args, now),
                    "cancel_deep_brain" if args.is_empty() => {
                        self.stop_omni_question(Some("Cancelled."));
                        self.omni.result(&call_id, "Cancelled.");
                    }
                    tool if direct_tool(tool) => self.run_omni_tool(ToolOwner::Voice(call_id), tool, &args, now),
                    _ => self.omni.result(&call_id, "Unknown voice tool."),
                },
                OmniEvent::Warning(why) => self.log.add(Who::Note, why),
                OmniEvent::Failed(why) => {
                    self.notice = Some(format!("Elvis is using local voice. {why}"));
                    self.log.add(Who::Note, why);
                    self.attach_omni(None, Some(voice));
                    return false;
                }
            }
        }

        if self.omni.deep.as_ref().and_then(|deep| deep.awaiting_picture.as_ref()).is_some_and(|(_, until)| now.at >= *until) {
            self.capture = None;
            self.encoding = None;
            self.omni.picture(Err("the camera gave none".into()));
        }
        if generation == self.omni.generation {
            for event in deep_events {
                let Some(deep) = &mut self.omni.deep else { break };
                let answer = match event {
                    ChatEvent::Delta(text) => { deep.answer.push_str(&text); continue }
                    ChatEvent::ToolCall { name, args } => {
                        let owner = ToolOwner::Deep { generation, index: deep.replies.len() };
                        deep.replies.push(None);
                        deep.awaiting_replies += 1;
                        if deep_tool(&name) {
                            self.run_omni_tool(owner, &name, &args, now);
                        } else {
                            self.omni.tool_finished(&owner, super::tools::failed(&name, "this tool is unavailable to the planner"));
                        }
                        continue;
                    }
                    ChatEvent::TurnDone { tool_calls: 0, .. } if deep.answer.trim().is_empty() => "The planner returned no answer.".into(),
                    ChatEvent::TurnDone { tool_calls: 0, .. } => std::mem::take(&mut deep.answer),
                    ChatEvent::TurnDone { tool_calls, .. } if tool_calls == deep.replies.len() => {
                        deep.answer.clear();
                        deep.tools_done = true;
                        deep.send_replies();
                        continue;
                    }
                    ChatEvent::TurnDone { .. } => "The planner returned an incomplete tool batch.".into(),
                    ChatEvent::Failed(why) => format!("The planner could not answer: {why}"),
                    ChatEvent::ContextFull => "The planner ran out of context.".into(),
                    ChatEvent::Loading { .. } | ChatEvent::Ready { .. } | ChatEvent::Working(_) => continue,
                };
                if let Some(finished) = self.omni.deep.take() {
                    self.omni.result(&finished.call_id, &answer);
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{brain, call, done, now, Script, Told};
    use crate::embodied::{Mind, MindMode};
    use crate::ai::room::{Places, Room};
    use crate::audio::SPEECH_RATE;
    use crate::companion::play_modes::Play;
    use crate::test_alloc::measured;
    use crate::types::{DuckSnapshot, DuckSource};
    use crate::world::{World, WorldSnapshot};
    use std::{cell::{Cell, RefCell}, rc::Rc, time::Instant};

    #[test]
    fn hub_gets_the_full_voice_tool_set_and_typed_arguments() {
        let config = voice_config(Path::new("weights")).unwrap();
        assert_eq!(config.task, SYSTEM_PROMPT);
        assert!(config.early_flush);
        assert_eq!(config.barge_rms, Some(0.035));
        let json = parse_depth(config.tools_json.as_bytes(), TOOL_JSON_DEPTH).unwrap();
        let definitions = json.as_arr().unwrap();
        let specs = tools();
        assert_eq!(definitions.len(), specs.len());
        for (def, spec) in definitions.iter().zip(specs) {
            assert_eq!(def.get("type").and_then(Value::as_str), Some("function"));
            let function = def.get("function").unwrap();
            assert_eq!(function.get("name").and_then(Value::as_str), Some(spec.name.as_str()));
            assert_eq!(function.get("description").and_then(Value::as_str), Some(spec.description.as_str()));
            assert_eq!(function.get("parameters"), Some(&parse_depth(spec.parameters.as_bytes(), TOOL_JSON_DEPTH).unwrap()));
        }
        assert_eq!(arguments(r#"{"query":"What is \"blue\"?","needs_vision":true,"needs_room_map":false,"r":42,"yaw":-0.25}"#).unwrap(), [
            ("query".into(), "What is \"blue\"?".into()), ("needs_vision".into(), "true".into()),
            ("needs_room_map".into(), "false".into()), ("r".into(), "42".into()), ("yaw".into(), "-0.25".into()),
        ]);
        assert!(arguments("[]").is_err());
        assert!(arguments(r#"{"r":1,"r":2}"#).is_err());
    }

    #[test]
    fn zero_playout_room_delivers_controls_and_cancels_stale_replies() {
        let mut output = HubOutput::new();
        let mut events = Vec::with_capacity(CONTROL_BATCH + 1);
        output.queue("1", "Too late.");
        output.controls.extend([
            HubEvent::BargeIn { utterance_id: 7 }, HubEvent::SilentUnitDropped, HubEvent::SilentWindowEvicted,
            HubEvent::ToolCall { call_id: 2, name: "dance_party".into(), arguments: "{}".into() },
            HubEvent::Error("Disconnected.".into()),
        ]);
        output.drain(&mut events, |_| panic!("no playout credit"));
        assert!(output.pending.is_empty());
        assert!(matches!(events.as_slice(), [
            OmniEvent::BargeIn { utterance_id: 7 }, OmniEvent::SilentUnitDropped, OmniEvent::SilentWindowEvicted,
            OmniEvent::ToolCall { call_id, name, args }, OmniEvent::Failed(why),
        ] if call_id == "2" && name == "dance_party" && args.is_empty() && why == "Disconnected."));
        events.clear();
        output.room = 3;
        output.drain(&mut events, |pcm| {
            assert_eq!(pcm.len(), 3);
            pcm.fill(0.25);
            (8, pcm.len())
        });
        assert!(matches!(events.as_slice(), [OmniEvent::AudioChunk24k { utterance_id: 8, pcm }] if **pcm == [0.25; 3]));
        events.clear();
        assert_eq!(measured(|| {
            output.controls.push(HubEvent::SilentUnitDropped);
            output.drain(&mut events, |_| panic!("credit cannot carry to the next tick"));
        }), 0);
    }

    #[test]
    fn full_tool_mailbox_retries_owned_replies_in_order() {
        let mut output = HubOutput::new();
        output.queue("11", "First");
        output.queue("12", "Second");
        let mut sent = Vec::with_capacity(2);
        assert_eq!(measured(|| {
            output.flush(|id, text| {
                assert_eq!(id, 11);
                Err(TrySendError::Full(text))
            });
            output.flush(|id, text| { sent.push((id, text)); Ok(()) });
        }), 0);
        assert_eq!(sent, [(11, "First".into()), (12, "Second".into())]);
        assert!(output.pending.is_empty());
        output.queue("13", "Last");
        output.flush(|_, text| Err(TrySendError::Disconnected(text)));
        let mut events = Vec::new();
        output.drain(&mut events, |_| unreachable!());
        assert!(matches!(events.as_slice(), [OmniEvent::Failed(why)] if why.contains("13")));
    }

    #[derive(Default)]
    struct Worker {
        events: Vec<OmniEvent>,
        results: Vec<(String, String)>,
        mic: Vec<f32>,
        accepts: Option<usize>,
        credit: usize,
        resets: usize,
    }

    #[derive(Clone, Default)]
    struct Mock(Rc<RefCell<Worker>>);

    impl Mock {
        fn emit(&self, event: OmniEvent) {
            self.0.borrow_mut().events.push(event);
        }

        fn call(&self, id: &str, name: &str, args: &[(&str, &str)]) {
            self.emit(OmniEvent::ToolCall {
                call_id: id.into(), name: name.into(),
                args: args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(),
            });
        }

        fn say(&self, id: u64, pcm: &[f32]) {
            self.emit(OmniEvent::AudioChunk24k { utterance_id: id, pcm: Arc::from(pcm) });
        }
    }

    impl OmniTransport for Mock {
        fn push_mic_pcm(&mut self, pcm: &[f32]) -> usize {
            let mut worker = self.0.borrow_mut();
            let count = pcm.len().min(worker.accepts.unwrap_or(pcm.len()));
            worker.mic.extend_from_slice(&pcm[..count]);
            count
        }

        fn set_playout_room(&mut self, samples: usize) {
            self.0.borrow_mut().credit = samples;
        }

        fn poll(&mut self, out: &mut Vec<OmniEvent>) {
            let mut worker = self.0.borrow_mut();
            let queued: usize = worker.events.iter().filter_map(|e| match e {
                OmniEvent::AudioChunk24k { pcm, .. } => Some(pcm.len()),
                _ => None,
            }).sum();
            assert!(queued <= worker.credit);
            out.append(&mut worker.events);
        }

        fn push_tool_result(&mut self, id: &str, answer: &str) {
            self.0.borrow_mut().results.push((id.into(), answer.into()));
        }

        fn reset(&mut self) {
            let mut worker = self.0.borrow_mut();
            worker.resets += 1;
            worker.events.clear();
        }
    }

    struct Elvis {
        brain: Brain,
        duck: DuckSnapshot,
        voice: Voice,
        quick: Script,
        deep: Script,
        starts: Rc<Cell<usize>>,
        worker: Mock,
    }

    impl Elvis {
        fn new() -> Self {
            let mut elvis = Self::loading();
            elvis.worker.emit(OmniEvent::Ready);
            elvis.tick(0.);
            elvis
        }

        fn loading() -> Self {
            let (mut brain, quick, duck, mut voice) = brain();
            let (deep, starts) = (Script::default(), Rc::new(Cell::new(0)));
            let (script, count) = (deep.clone(), starts.clone());
            brain.omni.start_deep = Box::new(move |_| {
                count.set(count.get() + 1);
                Box::new(script.clone())
            });
            let worker = Mock::default();
            brain.attach_omni(Some(Box::new(worker.clone())), Some(&mut voice));
            brain.speaks = true;
            brain.mouth.speak_through(true, &mut voice);
            assert!(brain.omni_active());
            Self { brain, duck, voice, quick, deep, starts, worker }
        }

        fn tick(&mut self, at: f64) {
            self.brain.tick(&now(at, &self.duck), &mut self.voice);
        }

        fn no_chat(&self) {
            assert_eq!(self.starts.get(), 0);
            assert!(self.deep.told().is_empty() && self.quick.told().is_empty());
        }
    }

    #[test]
    fn microphone_discards_capture_until_ready_on_start_and_reset() {
        let mut elvis = Elvis::loading();
        elvis.brain.ears.listen_to_robot_for_test();
        let mic = [1000; 320];
        for round in 0..2 {
            let at = f64::from(round);
            if round != 0 {
                elvis.brain.cancel(Some(&mut elvis.voice));
            }
            assert_eq!(elvis.brain.doing(), "Loading Omni Voice…");
            let sent = elvis.worker.0.borrow().mic.len();
            elvis.brain.ears.feed_robot_pcm_with_mouth(&mic, 1, Instant::now(), &mut elvis.brain.mouth);
            elvis.tick(at);
            assert_eq!(elvis.brain.doing(), "Loading Omni Voice…");
            elvis.worker.emit(OmniEvent::Ready);
            elvis.brain.ears.feed_robot_pcm_with_mouth(&mic, 1, Instant::now(), &mut elvis.brain.mouth);
            elvis.tick(at + 0.02);
            assert_eq!(elvis.worker.0.borrow().mic.len(), sent);
            assert_eq!(elvis.brain.doing(), "Listening");
            elvis.brain.ears.feed_robot_pcm_with_mouth(&mic, 1, Instant::now(), &mut elvis.brain.mouth);
            elvis.tick(at + 0.04);
            assert_eq!(elvis.worker.0.borrow().mic.len(), sent + mic.len());
        }
    }

    #[test]
    fn detaching_drops_the_worker_and_a_fresh_session_never_repeats_prefill() {
        let (mut brain, _, duck, mut voice) = brain();
        let dir = std::env::temp_dir().join(format!("duck-omni-mind-{}", std::process::id()));
        brain.mind = Rc::new(RefCell::new(Mind::new(dir)));
        for mode in [MindMode::LocalFast, MindMode::LocalDeep26B, MindMode::EmbodiedAgent] {
            brain.choose_mind(mode, 1., Some(&mut voice));
            let worker = Mock::default();
            worker.emit(OmniEvent::Ready);
            brain.attach_omni(Some(Box::new(worker.clone())), Some(&mut voice));
            brain.choose_mind(MindMode::OmniDuplex, 2., Some(&mut voice));
            assert!(brain.omni_active() && !brain.omni.ready);
            brain.tick(&now(2., &duck), &mut voice);
            assert!(brain.omni.ready);
            brain.attach_omni(None, Some(&mut voice));
            assert!(!brain.omni_attached() && !brain.omni.ready);
            assert_eq!(Rc::strong_count(&worker.0), 1);
            assert_eq!(worker.0.borrow().resets, 0, "from {mode:?}");
        }
    }

    #[test]
    fn returning_to_a_retained_session_resets_it() {
        let mut elvis = Elvis::new();
        elvis.brain.choose_mind(MindMode::LocalDeep26B, 1., Some(&mut elvis.voice));
        assert!(elvis.brain.omni_attached() && !elvis.brain.omni_active());
        let resets = elvis.worker.0.borrow().resets;
        elvis.brain.choose_mind(MindMode::OmniDuplex, 2., Some(&mut elvis.voice));
        assert_eq!(elvis.worker.0.borrow().resets, resets + 1);
        assert!(elvis.brain.omni_active() && !elvis.brain.omni.ready);
    }

    #[test]
    fn hub_call_reaches_the_planner_and_returns_to_the_same_voice_call() {
        let mut elvis = Elvis::new();
        let mut output = HubOutput::new();
        output.controls.push(HubEvent::ToolCall {
            call_id: 42, name: "ask_deep_brain".into(),
            arguments: r#"{"query":"How do wings work?","needs_vision":false}"#.into(),
        });
        output.room = 320;
        output.drain(&mut elvis.worker.0.borrow_mut().events, |pcm| {
            pcm.fill(0.5);
            (1, pcm.len())
        });
        elvis.tick(1.);
        assert_eq!(elvis.deep.told(), [Told::Ask("How do wings work?".into())]);
        assert_eq!(elvis.brain.mouth.for_robot, [16383; 320]);
        elvis.deep.says([ChatEvent::Delta("Wings push air down.".into()), done(0)]);
        elvis.tick(1.02);
        assert_eq!(elvis.worker.0.borrow().results, [("42".into(), "Wings push air down.".into())]);
        assert!(elvis.quick.told().is_empty());
    }

    #[test]
    fn ten_minutes_of_listen_units_never_open_a_chat() {
        let mut elvis = Elvis::new();
        // One non-spoken listen unit per second, as emitted by the worker for unaddressed voices.
        for second in 0..600 {
            elvis.worker.emit(OmniEvent::SilentUnitDropped);
            elvis.tick(f64::from(second));
            elvis.brain.acts.clear();
        }
        elvis.no_chat();
        assert!(elvis.worker.0.borrow().results.is_empty() && elvis.brain.mouth.for_robot.is_empty());
        elvis.tick(600.);
        assert_eq!(measured(|| elvis.tick(600.01)), 0);
    }

    #[test]
    fn simple_voice_turn_streams_native_samples_and_retries_mic_backpressure() {
        let mut elvis = Elvis::new();
        elvis.brain.ears.listen_to_robot_for_test();
        elvis.worker.0.borrow_mut().accepts = Some(160);
        let mic = std::array::from_fn::<_, 320, _>(|i| (i as i16 % 31 - 15) * 950);
        elvis.brain.ears.feed_robot_pcm_with_mouth(&mic, 1, Instant::now(), &mut elvis.brain.mouth);
        elvis.tick(0.);
        assert_eq!(elvis.worker.0.borrow().mic.len(), 160);
        let answer = [0.5, 0.25, 0., -0.5, 0.75];
        elvis.worker.say(1, &answer);
        elvis.tick(0.02);
        assert_eq!(elvis.worker.0.borrow().mic.len(), 320);
        assert!(elvis.worker.0.borrow().mic.iter().any(|sample| sample.abs() > 0.001));
        assert_eq!(SPEECH_RATE, 24_000);
        assert_eq!(elvis.brain.mouth.for_robot, answer.map(|v| (v * 32767.) as i16));
        elvis.worker.0.borrow_mut().accepts = Some(0);
        elvis.brain.ears.feed_robot_pcm_with_mouth(&mic, 1, Instant::now(), &mut elvis.brain.mouth);
        elvis.tick(0.04);
        elvis.brain.ears.forget();
        elvis.worker.0.borrow_mut().accepts = None;
        elvis.tick(0.06);
        assert_eq!(elvis.worker.0.borrow().mic.len(), 320, "discarded capture stays discarded");
        elvis.no_chat();
    }

    #[test]
    fn a_voice_tool_starts_the_game_in_the_same_tick() {
        let mut elvis = Elvis::new();
        elvis.brain.may_walk = true;
        elvis.worker.call("dance", "dance_party", &[]);
        elvis.tick(1.);
        assert_eq!(elvis.brain.companion.engine.playing(), Some(Play::Dance));
        elvis.worker.call("stop", "stop_playing", &[]);
        elvis.tick(1.02);
        assert_eq!(elvis.brain.companion.engine.playing(), None);
        assert!(elvis.worker.0.borrow().results.iter().any(|(id, reply)| id == "stop" && reply.contains(r#""ok":true"#)));
        elvis.no_chat();
    }

    #[test]
    fn only_a_requested_question_and_attachments_reach_the_planner() {
        let mut elvis = Elvis::new();
        let (world, mut updates, _orders) = World::detached();
        updates.publish(WorldSnapshot { at: 1., source: DuckSource::Sim, ..WorldSnapshot::default() });
        elvis.brain.room = Some(Room::new(world, Places::default()));
        elvis.brain.log.add(Who::Operator, "Some unrelated room chatter.");
        let query = "Why are shadows longer at sunset?";
        elvis.worker.call("sky", "ask_deep_brain", &[("query", query), ("needs_vision", "true"), ("needs_room_map", "true")]);
        elvis.worker.say(1, &[0.25; 240]);
        elvis.tick(1.);
        assert_eq!(elvis.brain.mouth.for_robot.len(), 240);
        assert_eq!(elvis.starts.get(), 1);
        assert!(elvis.deep.told().is_empty() && elvis.brain.acts.contains(&Act::Look));
        let capture = elvis.brain.begin_capture();
        elvis.brain.see(capture, Ok(ToolImage { label: "camera".into(), png: Arc::from([1u8]) }));
        let map = elvis.brain.room.as_ref().unwrap().summary(&elvis.duck, 1.).unwrap();
        assert_eq!(elvis.deep.told(), [Told::Picture, Told::Ask(format!("{query}\n\n[Room map: {map}]"))]);
        // A planner can operate the existing projector. Only its final answer is spoken by Omni.
        let model = [("title", "Sun and shadow"), ("dialect", "sandbox"), ("splash_code", crate::projector::presets::HINT_SANDBOX)];
        elvis.deep.says([ChatEvent::Delta("Looking.".into()), call("project_model_3d", &model), done(1)]);
        elvis.tick(1.02);
        assert!(elvis.brain.acts.iter().any(|act| matches!(act, Act::Project(crate::projector::ProjectorContent::Model3d { .. }))));
        assert!(elvis.deep.told().is_empty() && elvis.brain.projects());
        elvis.brain.projected(Ok(()));
        elvis.tick(1.03);
        assert_eq!(elvis.deep.told(), [Told::Answer(vec![false])]);
        elvis.deep.says([ChatEvent::Delta("The Sun is low.".into()), done(0)]);
        elvis.tick(1.04);
        assert_eq!(elvis.worker.0.borrow().results, [("sky".into(), "The Sun is low.".into())]);
        assert!(elvis.quick.told().is_empty());
    }

    #[test]
    fn barge_in_hushes_both_speakers_and_stops_the_deep_turn_in_one_frame() {
        let mut elvis = Elvis::new();
        elvis.worker.call("head", "look_head", &[]);
        elvis.worker.call("one", "ask_deep_brain", &[("query", "How old is the Moon?")]);
        elvis.worker.say(7, &[0.25; 960]);
        elvis.tick(1.);
        assert_eq!(elvis.deep.told(), [Told::Ask("How old is the Moon?".into())]);
        assert_eq!(elvis.brain.mouth.for_robot.len(), 960);
        elvis.brain.mouth.speak_through(false, &mut elvis.voice);
        elvis.worker.say(7, &[0.25; 480]);
        elvis.tick(1.02);
        assert_eq!(elvis.voice.unplayed(), 480);
        assert!(matches!(elvis.brain.omni_tools.as_slice(), [(_, ToolOwner::Voice(id))] if id == "head"));
        elvis.deep.says([ChatEvent::Delta("Too late.".into()), done(0)]);
        elvis.worker.emit(OmniEvent::BargeIn { utterance_id: 7 });
        elvis.worker.say(7, &[0.4; 80]);
        elvis.tick(1.04);
        assert!(elvis.brain.omni_tools.is_empty());
        assert_eq!(elvis.deep.told(), [Told::Stop]);
        assert!(elvis.brain.acts.contains(&Act::Send(UiCmd::Hush)));
        assert!(elvis.brain.mouth.for_robot.is_empty() && elvis.voice.unplayed() == 0);
        assert!(elvis.worker.0.borrow().results.is_empty());
        elvis.worker.say(8, &[0.4; 80]);
        elvis.tick(1.06);
        assert_eq!(elvis.voice.unplayed(), 80);
        elvis.tick(1.5);
        assert!(elvis.worker.0.borrow().results.is_empty());
    }

    #[test]
    fn cancellation_closes_both_call_ids_and_disconnect_restores_local_voice() {
        let mut elvis = Elvis::new();
        elvis.worker.call("a", "ask_deep_brain", &[("query", "When did dinosaurs live?")]);
        elvis.tick(1.);
        assert_eq!(elvis.deep.told(), [Told::Ask("When did dinosaurs live?".into())]);
        elvis.worker.call("b", "cancel_deep_brain", &[]);
        elvis.tick(1.02);
        assert_eq!(elvis.deep.told(), [Told::Stop]);
        assert_eq!(elvis.worker.0.borrow().results, [("a".into(), "Cancelled.".into()), ("b".into(), "Cancelled.".into())]);
        elvis.worker.emit(OmniEvent::Failed("Voice session closed.".into()));
        elvis.tick(1.04);
        assert!(!elvis.brain.omni_active());
        assert_eq!(elvis.brain.notice.as_deref(), Some("Elvis is using local voice. Voice session closed."));
        assert_eq!(elvis.brain.mind.borrow().mode(), super::super::MindMode::LocalFast);
        elvis.brain.ask_at(1.06, "What color is the moon?", false, Some(&mut elvis.voice));
        assert!(elvis.quick.told().iter().any(|told| matches!(told, Told::Ask(q) if q.contains("moon"))));
    }
}
