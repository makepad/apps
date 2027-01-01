//! The way in for an agent: `elvis.perceive`, `elvis.act` and `elvis.wait_event`, on this process's own remote
//! endpoint. Both doors lead to one [`Mind`], which refuses everything until the operator lets an agent in.
//!
//! - As tools of the service `elvis` (MCP, and `makepad inspect <app> call elvis.perceive '{..}'`) a request is held on
//!   the caller's side until it is answered: `wait_event` really waits, and a picture is always a fresh one.
//! - As commands of the app's inspector (`elvis.perceive`, ..) each is answered by the screen's thread at once, which
//!   may not wait: where there is no event yet the answer says `"pending":true`, and the picture comes with the next one.
use super::act::Args;
use super::{Answer, SharedMind};
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{Risk, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{obj, parse, s, Value};
use makepad_widgets::makepad_platform::remote::{register_app_command, register_app_query};
use makepad_widgets::{Cx, Event};
use std::time::Instant;

/// What every request takes, and what those that perceive take besides.
macro_rules! who { () => { r#""agent":{"type":"string","description":"needed: a name of your own, the same one with every request. The first one to ask holds the duck until it asks for nothing for a minute or calls off the last request it waits for, and others are refused"}"# } }
macro_rules! image { () => { r#""include_image":{"type":"boolean","description":"a fresh picture of the head camera, as the path of a PNG; true if left out"},"max_width":{"type":"integer","description":"its longest side in pixels; 640 if left out"},"annotate_sam":{"type":"boolean","description":"not available yet"}"# } }
const PERCEIVE: &str = concat!(image!(), ",", who!());
const WAIT: &str = concat!(r#""after_seq":{"type":"integer","description":"the last event you know, event_seq of elvis.perceive; the newest one if left out"},"timeout_ms":{"type":"integer","description":"15000 if left out, at most 50000"},"#, image!(), ",", who!());
const ACT: &str = concat!(
    r#""op":{"type":"string","enum":["go_to","explore_frontier","scan_room","look_at","follow","kick","speak","emote","lights","project","remember_place","stop"]},"#,
    r#""place":{"type":"string","description":"go_to: a named place or a thing"},"x":{"type":"number","description":"go_to: m, in the frame of pose and world"},"y":{"type":"number"},"#,
    r#""max_dist_m":{"type":"number","description":"explore_frontier: the longest way, m"},"yaw_rad":{"type":"number","description":"look_at: positive is left"},"pitch_rad":{"type":"number","description":"look_at: positive is down"},"#,
    r#""target":{"type":"string","description":"follow: person, or the label or id of a thing to walk up to; lights: a light or a room, all if left out"},"object_id":{"type":"integer","description":"kick: the ball"},"#,
    r#""text":{"type":"string","description":"speak: at most 400 characters"},"kind":{"type":"string","description":"emote: happy, curious, nod, shake, dance, quack; project: splash, model, synth, browser, clear"},"#,
    r#""on":{"type":"boolean","description":"lights"},"rgb":{"type":"string","description":"lights: #rrggbb or r,g,b"},"name":{"type":"string","description":"remember_place"},"#,
    r#""title":{"type":"string"},"caption":{"type":"string"},"splash_code":{"type":"string","description":"project splash or model: the whole program"},"dialect":{"type":"string","enum":["sandbox","fab"]},"splash_score":{"type":"string","description":"project synth"},"url":{"type":"string","description":"project browser"},"#,
    who!()
);

const BRIEF: &str = "Elvis, a small two-legged robot duck, or its simulator. You can be its mind: perceive gives a picture, the pose, the map's things, places and frontiers, and what was said; act moves, speaks and shows; \
wait_event tells when something is done or somebody talks. All of it is refused until the person at the duck chooses Embodied Agent in its window, and the duck stays safe by itself: it refuses what its operator has not allowed. \
Walks take a while: act answers at once with a skill_id, and wait_event tells how it ended.";

const ABOUT: [(&str, &str, &str); 3] = [
    ("perceive", "The duck's state now: pose, room, what was heard, the running skill, and a fresh picture of its head camera as the path of a file.", PERCEIVE),
    ("act", "Has the duck do something. Answers whether it was accepted, with a skill_id, or why not.", ACT),
    ("wait_event", "Waits for the next event after after_seq: skill_finished, skill_blocked, speech_heard, person_seen, object_spotted, picked_up, estop. Answers with it and the state, or with event null when the time is over.", WAIT),
];

fn manifest() -> ServiceManifest {
    ABOUT.iter().fold(ServiceManifest::new("elvis", "Elvis", BRIEF), |manifest, (name, about, properties)| {
        let (required, risk) = if *name == "act" { (r#""op","agent""#, Risk::Act) } else { (r#""agent""#, Risk::Read) };
        manifest.with_tool(ToolDef::new(*name, *about, format!(r#"{{"type":"object","properties":{{{properties}}},"required":[{required}],"additionalProperties":false}}"#), risk))
    })
}

/// What the inspector's commands find the mind by.
struct Door {
    mind: SharedMind,
    clock: Instant,
}

fn at_once(cx: &mut Cx, ask: impl FnOnce(&mut super::Mind, f64) -> Answer) -> Vec<String> {
    let answer = match cx.get_global_ref::<Door>() {
        Some(door) => ask(&mut door.mind.borrow_mut(), door.clock.elapsed().as_secs_f64()),
        None => Err(super::NOT_ENABLED.into()),
    };
    vec![answer.unwrap_or_else(|why| obj(vec![("err", s(why))]).to_json())]
}

/// A tool's arguments, each as a text. What is no plain value is a list of numbers, such as a colour.
fn read_args(json: &str) -> Result<Args, String> {
    let plain = |value: &Value| match value {
        Value::Str(text) => Some(text.clone()),
        Value::Int(_) | Value::F64(_) | Value::Bool(_) => Some(value.to_json()),
        _ => None,
    };
    let Value::Obj(pairs) = parse(if json.trim().is_empty() { b"{}" } else { json.as_bytes() })? else { return Err("the arguments must be one object".into()) };
    pairs.into_iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| {
        let text = match &value {
            Value::Arr(parts) => parts.iter().map(plain).collect::<Option<Vec<_>>>().map(|parts| parts.join(",")),
            value => plain(value),
        };
        text.ok_or_else(|| format!("{key} must be a plain value")).map(|text| (key, text))
    }).collect()
}

/// The app's end of both doors.
pub struct Remote {
    port: Option<AiServicePort>,
    mind: SharedMind,
    clock: Instant,
}

impl Remote {
    pub fn open(cx: &mut Cx, mind: SharedMind, clock: Instant) -> Self {
        cx.set_global(Door { mind: mind.clone(), clock });
        register_app_query("elvis.perceive", "agent= [include_image=] [max_width=]", "the duck's state, with a picture of its head camera", |_| PERCEIVE, |cx, _, args| at_once(cx, |mind, at| mind.perceive_now(args.to_vec(), at)));
        register_app_command("elvis.act", "agent= op= ..", "has the duck do something: accepted, skill_id, refused_reason", |_| ACT, |cx, _, args| at_once(cx, |mind, at| mind.act(args.to_vec(), at)));
        register_app_query("elvis.wait_event", "agent= [after_seq=] [timeout_ms=]", "the next event with the duck's state, or pending", |_| WAIT, |cx, _, args| at_once(cx, |mind, at| mind.event_now(args.to_vec(), at)));
        Self { port: AiServicePort::open(cx, manifest()), mind, clock }
    }

    /// Takes the requests that have come. It waits for none.
    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        let Some(port) = &mut self.port else { return };
        let events = port.handle_event(cx, event);
        if events.is_empty() {
            return;
        }
        let (mut mind, at) = (self.mind.borrow_mut(), self.clock.elapsed().as_secs_f64());
        for event in events {
            match event {
                PortEvent::Call(call) => match read_args(&call.args) {
                    Ok(args) => mind.ask(&call.call_id, &call.tool, args, at),
                    Err(why) => port.reply(ToolResult::refused(&call.call_id, why)),
                },
                PortEvent::Cancel { call_id } => mind.forget_call(&call_id),
                _ => {}
            }
        }
        drop(mind);
        self.answer();
    }

    /// Sends the answers that are there by now.
    pub fn answer(&mut self) {
        let answers = self.mind.borrow_mut().take_answers();
        let Some(port) = &self.port else { return };
        for (call_id, answer) in answers {
            port.reply(match answer {
                Ok(json) => ToolResult::ok(call_id, json, ""),
                Err(why) => ToolResult::refused(call_id, why),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_is_whole_and_takes_what_it_says() {
        let manifest = manifest();
        manifest.validate().unwrap();
        assert_eq!(manifest.tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["perceive", "act", "wait_event"]);
        for tool in &manifest.tools {
            parse(tool.parameters.as_bytes()).unwrap();
        }
        let args = read_args(r#"{"op":"lights","on":true,"rgb":[255,200,120],"target":null}"#).unwrap();
        assert_eq!(args, [("op", "lights"), ("on", "true"), ("rgb", "255,200,120")].map(|(key, value)| (key.to_string(), value.to_string())));
        assert!(read_args("").unwrap().is_empty());
        for broken in ["[]", "{", r#"{"op":{"a":1}}"#, r#"{"rgb":[[1]]}"#] {
            assert!(read_args(broken).is_err(), "{broken}");
        }
    }
}
