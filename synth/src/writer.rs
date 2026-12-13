//! The writers: one chat turn with a system text, answered by the model the
//! person picked in the chat (`makepad_app_aichat::AiSettings`: the hub's
//! local model, their own Claude Code or Codex, the Claude API, under the
//! local-only lock). The editor panel's makers, the melody variants and the
//! batch's composers (`music_iter::gen::Writer`) all write through it. The
//! batch's director may search the song library while it plans, and a
//! producer's revision gets the scorecard notes, spectrogram and an audio excerpt.

use makepad_ai_services::engine::models::build_model;
use makepad_ai_services::engine::{Model, ModelAudio, ModelEvent, ModelImage, ToolDefinition};
use makepad_midi_library::tools;
use makepad_music_iter::gen::{ToolImage, TurnMonitor, Writer};
use makepad_strict_json::{self as json, Value as Json};

/// One turn: `turns` alternate user, assistant, user …; the last is the
/// ask. Each piece of the answer goes to `delta` as it comes.
pub fn turn(system: &str, turns: &[String], cancel: &dyn Fn() -> bool, monitor: &TurnMonitor, delta: &mut dyn FnMut(&str)) -> Result<String, String> {
    if cancel() {
        return Err("stopped".into());
    }
    turn_with(chat_model()?, system, turns, Extras::default(), cancel, monitor, delta)
}

fn chat_model() -> Result<Box<dyn Model>, String> {
    let settings = makepad_app_aichat::AiSettings::load();
    build_model(&settings.provider, settings.local_only).map_err(|why| format!("no model to write with ({why}): pick one in the chat"))
}

/// What a turn has beyond its words.
#[derive(Default)]
struct Extras<'a> {
    /// Tools the model may call, and what answers them.
    tools: Vec<ToolDefinition>,
    run: Option<&'a dyn Fn(&str, &Json) -> Result<Json, String>>,
    /// Pictures that go with the ask.
    images: &'a [ToolImage],
    audio: Option<ModelAudio>,
}

/// The song library's reading tools, as the chat's model is offered them.
fn library_tools() -> Vec<ToolDefinition> {
    tools::TOOLS.iter().filter(|t| matches!(t.name, "midi_lookup" | "midi_transcribe"))
        .map(|t| ToolDefinition { name: t.name.into(), description: t.description.into(), parameters: t.input.into() })
        .collect()
}

fn turn_with(mut model: Box<dyn Model>, system: &str, turns: &[String], extras: Extras, cancel: &dyn Fn() -> bool, monitor: &TurnMonitor, delta: &mut dyn FnMut(&str)) -> Result<String, String> {
    model.configure(system, &extras.tools)?;
    // A stateless turn: the conversation so far is told in the ask.
    let text = match turns.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, before)) => {
            let mut text = String::from("The conversation so far:\n");
            for (i, t) in before.iter().enumerate() {
                text.push_str(if i % 2 == 0 { "\n[you were asked]\n" } else { "\n[you answered]\n" });
                text.push_str(t);
            }
            text.push_str("\n\n[now]\n");
            text.push_str(last);
            text
        }
        None => return Err("nothing to ask".into()),
    };
    if !extras.images.is_empty() {
        let images = extras.images.iter().map(|i| ModelImage { label: i.label.clone(), png: i.png.clone() }).collect();
        // A model without vision writes from the words alone.
        if let Err(why) = model.attach_images(images) {
            makepad_widgets::log!("no picture for the model: {why}");
        }
    }
    if let Some(clip) = extras.audio {
        if model.takes_audio() {
            if let Err(why) = model.attach_audio(vec![clip]) {
                makepad_widgets::log!("no audio for the model: {why}");
            }
        }
    }
    let activity = monitor.begin();
    model.send_user(&text, "");
    let mut out = String::new();
    // The turn waits on the model's reply: it holds no CPU permit meanwhile, so
    // a pool running it keeps its workers for other jobs (the editor's loads).
    // The model ends here too: closing a live CLI can wait for its child.
    makepad_widgets::makepad_platform::thread::without_permit(move || {
        loop {
            if cancel() {
                model.cancel();
                return Err("stopped".into());
            }
            let events = model.poll();
            if !events.is_empty() {
                activity.progress();
            }
            for event in events {
                match event {
                    ModelEvent::Delta(piece) => {
                        out.push_str(&piece);
                        delta(&piece);
                    }
                    ModelEvent::ToolCall { call_id, name, args } => {
                        let offered = extras.tools.iter().any(|t| t.name == name);
                        let answer = match extras.run.filter(|_| offered) {
                            Some(run) => run(&name, &json::parse(args.as_bytes()).unwrap_or(Json::Obj(Vec::new()))),
                            None => Err("no such tool here: answer in text".into()),
                        };
                        match answer {
                            Ok(value) => model.send_tool_result(&call_id, &value.to_json(), false),
                            Err(why) => model.send_tool_result(&call_id, &why, true),
                        }
                    }
                    // With results owed the turn goes on; what was said before
                    // the calls is not the answer.
                    ModelEvent::TurnDone { tool_calls } if tool_calls > 0 => out.clear(),
                    ModelEvent::TurnDone { .. } => return Ok(out),
                    ModelEvent::Error(error) => return Err(error),
                    _ => {}
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    })
}

/// The batch hands the writer the PNG and weakest scorecard lines, with the
/// whole score in the preceding reply. Meter the same buses as the scorecard
/// in one pass, without retaining full-length stem buffers for a second time.
fn producer_feedback(turns: &[String], hears: bool, cancel: &dyn Fn() -> bool) -> Option<(String, Option<ModelAudio>)> {
    use makepad_midi_library::sound;
    use makepad_score_live::{listen::{ActiveLevel, BusTap}, render::render_loaded, NoSamples, PrepareControl, RenderOpts};
    let [.., reply, _critique] = turns else { return None };
    let (_, _, source) = makepad_music_iter::gen::parse_song(reply)?;
    let control = PrepareControl::default();
    let loaded = makepad_score_live::load_controlled(&source, &control).ok()?;
    let loops: Vec<_> = loaded.doc.loops.iter().enumerate().map(|(i, l)| (l.name.clone(), i)).collect();
    let mut tap = BusTap::new(&loaded.doc, &loops, loops.len());
    let mut levels = vec![ActiveLevel::default(); loops.len()];
    let mut bus = ActiveLevel::default();
    let mix = render_loaded(loaded, &RenderOpts::default(), &NoSamples, &control, &mut |frame, player| {
        if cancel() { control.cancel(); return; }
        let pass = tap.observe(frame, player);
        for i in 0..pass.frames {
            bus.push(pass.bus[0][i], pass.bus[1][i]);
            for (level, part) in levels.iter_mut().zip(&pass.parts) {
                level.push(part[0][i], part[1][i]);
            }
        }
    }).ok()?;
    if cancel() { return None; }
    let master = sound::loudness::measure(&mix.left, &mix.right, mix.rate as f64);
    let whole = bus.db();
    let stems = loops.iter().zip(levels).filter_map(|((name, _), level)| {
        let db = level.db();
        (db > -180.0).then(|| format!("{name} {:+.1}", db - whole))
    }).collect::<Vec<_>>().join(", ");
    let text = format!("Scorecard v2 master {:.1} LUFS integrated, {:.1} dBTP true peak, {:.1} LU range. Active loop levels in dB relative to the bus: {stems}.", master.lufs, master.true_peak, master.lra);
    let audio = if hears && !cancel() {
        sound::listen_clip(&mix, 0.0, sound::MAX_TOOL_AUDIO_BYTES).map(|clip| ModelAudio { label: clip.label, wav: clip.wav })
    } else { None };
    Some((text, audio))
}

/// The batch's and the learner's writer.
#[derive(Default)]
pub struct AiWriter {
    pub monitor: TurnMonitor,
}

impl Writer for AiWriter {
    fn chat(&self, system: &str, turns: &[String], cancel: &dyn Fn() -> bool) -> Result<String, String> {
        turn(system, turns, cancel, &self.monitor, &mut |_| {})
    }

    /// The MCP server the batch offers is the song library, which this app
    /// links: its tools run here, for whichever model the person picked.
    fn chat_with(&self, system: &str, turns: &[String], cancel: &dyn Fn() -> bool, mcp: Option<&(String, String)>) -> Result<String, String> {
        if mcp.is_none() {
            return self.chat(system, turns, cancel);
        }
        if cancel() {
            return Err("stopped".into());
        }
        let extras = Extras { tools: library_tools(), run: Some(&tools::call_library), ..Extras::default() };
        turn_with(chat_model()?, system, turns, extras, cancel, &self.monitor, &mut |_| {})
    }

    fn chat_seeing(&self, system: &str, turns: &[String], cancel: &dyn Fn() -> bool, images: &[ToolImage]) -> Result<String, String> {
        if cancel() {
            return Err("stopped".into());
        }
        let model = chat_model()?;
        let hears = model.takes_audio();
        let mut turns = turns.to_vec();
        let audio = match producer_feedback(&turns, hears, cancel) {
            Some((levels, audio)) => {
                if let Some(ask) = turns.last_mut() {
                    ask.push_str("\n\n");
                    ask.push_str(&levels);
                }
                audio
            }
            None => None,
        };
        if cancel() { return Err("stopped".into()); }
        if hears && audio.is_none() { makepad_widgets::log!("no rendered clip for the producer"); }
        let seen = turn_with(model, system, &turns, Extras { images, audio, ..Extras::default() }, cancel, &self.monitor, &mut |_| {});
        match seen {
            // A picture the model cannot take costs the picture, not the turn.
            Err(why) if !cancel() => {
                makepad_widgets::log!("the turn with a picture failed ({why}); asking again in text");
                self.chat(system, &turns, cancel)
            }
            reply => reply,
        }
    }

    fn label(&self) -> String {
        let settings = makepad_app_aichat::AiSettings::load();
        format!("the chat's model ({})", settings.provider.slug())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// What the model was told: its tools, its pictures and the results.
    #[derive(Default)]
    struct Told {
        tools: Vec<String>,
        pictures: usize,
        hears: bool,
        audio: Vec<ModelAudio>,
        results: Vec<(String, String, bool)>,
    }

    /// Calls the library once, then answers.
    struct Script(Arc<Mutex<Told>>, Vec<Vec<ModelEvent>>);

    impl Model for Script {
        fn label(&self) -> String {
            "script".into()
        }
        fn configure(&mut self, _: &str, tools: &[ToolDefinition]) -> Result<(), String> {
            self.0.lock().unwrap().tools = tools.iter().map(|t| t.name.clone()).collect();
            Ok(())
        }
        fn send_user(&mut self, _: &str, _: &str) {}
        fn send_tool_result(&mut self, call_id: &str, text: &str, is_error: bool) {
            self.0.lock().unwrap().results.push((call_id.into(), text.into(), is_error));
        }
        fn attach_images(&mut self, images: Vec<ModelImage>) -> Result<(), String> {
            self.0.lock().unwrap().pictures = images.len();
            Err("this model cannot look at images".into())
        }
        fn takes_audio(&self) -> bool { self.0.lock().unwrap().hears }
        fn attach_audio(&mut self, audio: Vec<ModelAudio>) -> Result<(), String> {
            self.0.lock().unwrap().audio = audio;
            Ok(())
        }
        fn cancel(&mut self) {}
        fn reset(&mut self) {}
        fn poll(&mut self) -> Vec<ModelEvent> {
            if self.1.is_empty() { Vec::new() } else { self.1.remove(0) }
        }
    }

    #[test]
    fn the_producer_hears_the_previous_score_only_when_the_model_accepts_audio() {
        let source = r#"use mod.score.*
let clock = Clock{bpm: 120}
let kit = Drums{kit: @chip}
let kick = Loop{play: kit hits: "x...x...x...x..."}
let a = Section{bars: 1 loops: [kick] next: @stop}
Score{clock kit kick a arrange: [a]}"#;
        let turns = vec!["write".into(), source.into(), "revise".into()];
        let (levels, audio) = producer_feedback(&turns, true, &|| false).expect("render");
        let audio = audio.expect("audio of the score");
        assert!(levels.contains("LUFS") && levels.contains("dBTP") && levels.contains("kick +0.0"), "{levels}");
        assert_eq!(producer_feedback(&turns, false, &|| false), Some((levels, None)));
        assert!(audio.wav.starts_with(b"RIFF") && audio.label.contains("24000 Hz stereo"));
        assert!(audio.wav[44..].iter().any(|b| *b != 0));
        assert!(producer_feedback(&turns, true, &|| true).is_none());
        for hears in [false, true] {
            let told = Arc::new(Mutex::new(Told { hears, ..Told::default() }));
            let script = vec![vec![ModelEvent::Delta("revision".into()), ModelEvent::TurnDone { tool_calls: 0 }]];
            let model = Box::new(Script(told.clone(), script));
            let picture = ToolImage { label: "render".into(), png: vec![1].into() };
            let extras = Extras { images: &[picture], audio: Some(audio.clone()), ..Extras::default() };
            let reply = turn_with(model, "s", &turns, extras, &|| false, &TurnMonitor::default(), &mut |_| {});
            assert_eq!(reply.as_deref(), Ok("revision"));
            let told = told.lock().unwrap();
            assert_eq!(told.pictures, 1);
            assert_eq!(told.audio.len(), usize::from(hears));
        }
    }

    #[test]
    fn the_directors_tools_reach_the_model_and_a_picture_it_cannot_take_is_no_error() {
        let told = Arc::new(Mutex::new(Told::default()));
        let call = |id: &str, name: &str| ModelEvent::ToolCall { call_id: id.into(), name: name.into(), args: r#"{"query": "italo"}"#.into() };
        let script = vec![
            vec![ModelEvent::Delta("Looking.".into()), call("a", "midi_lookup"), call("b", "score_write"), ModelEvent::TurnDone { tool_calls: 2 }],
            vec![ModelEvent::Delta("=== CONCEPT 1".into()), ModelEvent::TurnDone { tool_calls: 0 }],
        ];
        let run = |name: &str, args: &Json| Ok(json::s(format!("{name} {}", args.get("query").and_then(Json::as_str).unwrap_or(""))));
        let picture = ToolImage { label: "render".into(), png: vec![1].into() };
        let extras = Extras { tools: library_tools(), run: Some(&run), images: std::slice::from_ref(&picture), audio: None };
        let model = Box::new(Script(told.clone(), script));
        let reply = turn_with(model, "s", &["plan".into()], extras, &|| false, &TurnMonitor::default(), &mut |_| {});
        assert_eq!(reply.as_deref(), Ok("=== CONCEPT 1"));
        let told = told.lock().unwrap();
        assert_eq!(told.tools, ["midi_lookup", "midi_transcribe"]);
        assert_eq!(told.pictures, 1);
        assert_eq!(told.results[0], ("a".into(), "\"midi_lookup italo\"".into(), false));
        assert!(told.results[1].2, "a tool that was not offered is refused");
    }
}
