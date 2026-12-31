//! The model that talks and acts for the duck. It runs on a hub: on this computer or in the local
//! network, wherever AI Hub finds one, or at `MAKEPAD_AI_HUB` first. Nothing is looked for before
//! the operator asks something.
//!
//! [`Brain::tick`] runs with every frame. It collects what the hub's threads have sent and hands
//! out [`Act`]s for the app to do; it waits for nothing.
pub mod tools;
pub mod vision;
pub mod voice;

use crate::audio::Voice;
use makepad_ai_hub::hub_chat::{stop_fleet_probes, ChatReach, HubChatConfig, HubChatSession};
use makepad_ai_hub::local_llm::{ChatEvent, LocalLlmConfig};
use makepad_ai_hub::providers::provider::ToolImage;
use makepad_ai_hub::speech::WakeHook;
use crate::types::{DuckSnapshot, DuckSource};
use makepad_widgets::makepad_platform::thread::{SignalToUI, TaskHandle};
use std::sync::Arc;
use tools::{Act, Now, Reply, Runner};
use voice::{Ears, Mic, Mouth};

const PROMPT: &str = "You are the mind of MicroDuck, a small two-legged robot duck, 20 cm tall. You speak as the duck: \
friendly, curious, in one to three short sentences of plain text without markup, because your answers are read aloud. \
Act through your tools when you are asked to do something, and say truthfully what came of it: a tool that failed did not happen. \
Look with look_camera before you tell what you see. Check duck_status before you walk, walk in short steps, and mind the nearest obstacle. \
When a tool is refused because of the E-STOP, do not try again: only the operator can release it.";

/// How long a question waits for its picture, s.
const PICTURE: f64 = 3.;
/// Lines of the conversation that stay on screen.
const LINES: usize = 200;

/// The conversation as the hub's session offers it.
trait Chat {
    fn ask(&self, text: String);
    fn answer(&self, replies: Vec<Reply>);
    fn attach(&self, image: ToolImage) -> Result<(), String>;
    fn stop(&self);
    fn poll(&self) -> Vec<ChatEvent>;
    fn route(&self) -> Option<String>;
}

impl Chat for HubChatSession {
    fn ask(&self, text: String) {
        self.send_user_turn(text);
    }

    fn answer(&self, replies: Vec<Reply>) {
        self.send_tool_results(replies);
    }

    fn attach(&self, image: ToolImage) -> Result<(), String> {
        self.attach_images(vec![image])
    }

    fn stop(&self) {
        self.cancel();
    }

    fn poll(&self) -> Vec<ChatEvent> {
        HubChatSession::poll(self)
    }

    fn route(&self) -> Option<String> {
        HubChatSession::route(self).map(|route| route.label())
    }
}

fn start_chat(wake: &WakeHook) -> Box<dyn Chat> {
    Box::new(HubChatSession::start(HubChatConfig {
        reach: ChatReach::Lan,
        // No weights of its own: this process loads no model.
        llm: LocalLlmConfig::new(Default::default()),
        preferred_model: std::env::var(makepad_ai_hub::hub::REQUIRED_MODEL_ENV).ok().map(|model| model.trim().to_string()).filter(|model| !model.is_empty()),
        max_tokens: None,
        thinking: Some(false),
        claude_model: None,
        system_prompt: PROMPT.into(),
        tools: tools::specs(),
        wake: Some(wake.clone()),
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Operator,
    Duck,
    Tool,
    Note,
}

/// What was said and done, as the screen shows it.
#[derive(Default)]
struct Log {
    lines: Vec<(Who, String)>,
    changed: bool,
}

impl Log {
    fn add(&mut self, who: Who, text: impl Into<String>) {
        self.changed = true;
        let over = (self.lines.len() + 1).saturating_sub(LINES);
        self.lines.drain(..over);
        self.lines.push((who, text.into()));
    }

    /// Lengthens the duck's last line, or begins one.
    fn go_on(&mut self, text: &str) {
        self.changed = true;
        match self.lines.last_mut() {
            Some((Who::Duck, line)) => line.push_str(text),
            _ => self.add(Who::Duck, text.trim_start()),
        }
    }
}

/// How far the turn is.
#[derive(Debug, Default, PartialEq)]
enum Turn {
    #[default]
    None,
    /// The question waits for its picture until then.
    Sees { question: String, until: Option<f64> },
    /// The model writes.
    Thinks,
    /// The model has ended with tool calls and waits for their answers.
    Acts,
}

pub struct Brain {
    chat: Option<Box<dyn Chat>>,
    turn: Turn,
    runner: Runner,
    pub mouth: Mouth,
    pub ears: Ears,
    /// Counts the pictures asked for; the newest that is still wanted, and the one being made ready.
    captures: u64,
    capture: Option<u64>,
    encoding: Option<(u64, TaskHandle<Result<ToolImage, String>>)>,
    pub acts: Vec<Act>,
    log: Log,
    /// The last sentence, not spoken yet.
    unspoken: String,
    /// What the hub is doing.
    phase: String,
    /// The operator lets the model see, and hear itself speak.
    pub sees: bool,
    pub speaks: bool,
    was_stopped: bool,
    /// The duck that the turn is for: which one, whether a robot is there, and its session.
    duck: (DuckSource, bool, u32),
    pub wake: WakeHook,
}

impl Default for Brain {
    fn default() -> Self {
        Self {
            chat: None,
            turn: Turn::None,
            runner: Runner::default(),
            mouth: Mouth::default(),
            ears: Ears::default(),
            captures: 0,
            capture: None,
            encoding: None,
            acts: Vec::new(),
            log: Log::default(),
            unspoken: String::new(),
            phase: String::new(),
            sees: true,
            speaks: true,
            was_stopped: false,
            duck: (DuckSource::Sim, false, 0),
            wake: Arc::new(SignalToUI::set_ui_signal),
        }
    }
}

impl Brain {
    /// Asks the model, with a picture of what the duck sees if `look`. A turn under way ends first.
    /// Returns whether the duck was walking for that one.
    pub fn ask(&mut self, text: &str, look: bool, voice: Option<&mut Voice>) -> bool {
        let look = look && self.sees;
        let text = match text.trim() {
            "" if look => "What do you see?",
            "" => return false,
            text => text,
        };
        let walked = self.cancel(voice);
        self.log.add(Who::Operator, text);
        self.turn = Turn::Sees { question: text.into(), until: None };
        if look {
            self.acts.push(Act::Look);
        } else {
            self.pose_question(None);
        }
        walked
    }

    /// Sends the question that waited.
    fn pose_question(&mut self, image: Option<ToolImage>) {
        let Turn::Sees { question, .. } = std::mem::take(&mut self.turn) else { return };
        let chat = self.chat.get_or_insert_with(|| start_chat(&self.wake));
        if let Some(Err(why)) = image.map(|image| chat.attach(image)) {
            self.log.add(Who::Note, format!("Without a picture: {why}"));
        }
        chat.ask(question);
        self.turn = Turn::Thinks;
    }

    /// [`Act::Look`] is being done: the number of its picture. Those before it are not wanted any more.
    pub fn begin_capture(&mut self) -> u64 {
        self.captures += 1;
        (self.capture, self.encoding) = (Some(self.captures), None);
        self.captures
    }

    /// The number of the picture that the model waits for and that has not come yet.
    pub fn wants_picture(&self) -> Option<u64> {
        self.capture.filter(|_| self.encoding.is_none() && (matches!(self.turn, Turn::Sees { .. }) || self.runner.looks()))
    }

    /// The wanted picture is being made ready to send.
    pub fn encode(&mut self, id: u64, task: TaskHandle<Result<ToolImage, String>>) {
        self.encoding = Some((id, task));
    }

    /// The picture with that number, ready to send, or why there is none.
    pub fn see(&mut self, id: u64, picture: Result<ToolImage, String>) {
        if self.capture.take_if(|wanted| *wanted == id).is_some() {
            self.take_picture(picture);
        }
    }

    fn take_picture(&mut self, picture: Result<ToolImage, String>) {
        // The operator may have changed their mind meanwhile.
        let picture = if self.sees { picture } else { Err("the operator has switched your vision off".into()) };
        if matches!(self.turn, Turn::Sees { .. }) {
            let image = picture.map_err(|why| self.log.add(Who::Note, format!("Without a picture: {why}"))).ok();
            self.pose_question(image);
        } else if self.runner.looks() {
            let seen = picture.and_then(|image| self.chat.as_ref().ok_or("the conversation is over")?.attach(image));
            self.runner.looked(seen);
        }
    }

    /// Ends the turn, its movements and its speech. Returns whether the duck was walking for it.
    pub fn cancel(&mut self, voice: Option<&mut Voice>) -> bool {
        if let Some(chat) = self.chat.as_ref().filter(|_| self.turn != Turn::None) {
            chat.stop();
            self.log.add(Who::Note, "Interrupted.");
        }
        self.turn = Turn::None;
        (self.capture, self.encoding) = (None, None);
        self.acts.clear();
        self.unspoken.clear();
        self.phase.clear();
        self.mouth.hush(voice);
        self.runner.clear()
    }

    /// Another duck is shown from now on, or none: nothing that was said to the one before may move it.
    /// Returns whether that one was walking for the turn.
    pub fn change_duck(&mut self, voice: Option<&mut Voice>) -> bool {
        self.ears.forget();
        self.cancel(voice)
    }

    /// Call it with the newest state before [`Self::tick`]. A robot that went away or came back by itself
    /// is another duck, see [`Self::change_duck`].
    pub fn follow(&mut self, duck: &DuckSnapshot, voice: Option<&mut Voice>) -> bool {
        let duck = (duck.source, duck.source == DuckSource::LiveLink && duck.connected, duck.session);
        std::mem::replace(&mut self.duck, duck) != duck && self.change_duck(voice)
    }

    /// Whether the duck may still object to what the model asked of it.
    pub fn settles(&self, at: f64) -> bool {
        self.runner.settles(at)
    }

    /// The operator's emergency stop: the turn, the walk and the speech end, and so does what was
    /// said into the microphone. The duck itself is stopped without the brain.
    pub fn on_estop(&mut self, voice: Option<&mut Voice>) {
        self.cancel(voice);
        self.ears.forget();
        self.was_stopped = true;
    }

    /// The operator moves the duck themselves.
    pub fn yield_walk(&mut self, at: f64) {
        self.runner.stop_walks("the operator took over", at);
    }

    /// Forgets the conversation; the next question begins a new one.
    pub fn start_over(&mut self) {
        self.chat = None;
        self.log = Log { changed: true, ..Log::default() };
    }

    /// Ends all sessions with the app. Their threads end by themselves; nothing waits for them.
    pub fn shut_down(&mut self) {
        stop_fleet_probes();
        self.cancel(None);
        (self.chat, self.mouth, self.ears) = (None, Mouth::default(), Ears::default());
    }

    pub fn is_busy(&self) -> bool {
        self.turn != Turn::None
    }

    /// Speaks whole sentences as they come; `all` also what has no end yet.
    fn speak(&mut self, all: bool) {
        let end = if all { self.unspoken.len() } else {
            let ends = self.unspoken.char_indices().zip(self.unspoken.chars().skip(1));
            ends.filter(|((_, c), next)| matches!(c, '.' | '!' | '?' | '…') && next.is_whitespace() || *c == '\n').map(|((at, c), _)| at + c.len_utf8()).last().unwrap_or(0)
        };
        if end > 0 {
            if self.speaks {
                self.mouth.say(&self.unspoken[..end], &self.wake);
            }
            self.unspoken.drain(..end);
        }
    }

    fn hear_model(&mut self, event: ChatEvent, now: &Now) {
        match event {
            ChatEvent::Loading { phase, .. } | ChatEvent::Working(phase) => self.phase = phase,
            ChatEvent::Ready { .. } => self.phase.clear(),
            ChatEvent::Delta(text) => {
                self.phase.clear();
                self.log.go_on(&text);
                self.unspoken.push_str(&text);
                self.speak(false);
            }
            ChatEvent::ToolCall { name, args } => {
                let words: Vec<_> = args.iter().map(|(key, value)| format!("{key} {}", value.trim())).collect();
                self.log.add(Who::Tool, format!("{name} {}", words.join(", ")));
                self.runner.call(&name, &args, now, &mut self.acts);
            }
            ChatEvent::TurnDone { tool_calls, .. } => {
                self.speak(true);
                self.phase.clear();
                self.turn = if tool_calls > 0 { Turn::Acts } else { Turn::None };
            }
            ChatEvent::Failed(why) => self.fail(why),
            ChatEvent::ContextFull => {
                self.fail("The conversation is full; the next question starts a new one.".into());
                self.chat = None;
            }
        }
    }

    fn fail(&mut self, why: String) {
        if self.runner.clear() {
            // The stick is let go by the duck's own deadman, but this is sooner.
            self.acts.push(tools::stand_still());
        }
        self.log.add(Who::Note, why);
        self.turn = Turn::None;
        self.unspoken.clear();
        self.phase.clear();
    }

    /// One frame. What is to be done is in [`Self::acts`] afterwards.
    pub fn tick(&mut self, now: &Now, voice: &mut Voice) {
        // Also a stop that did not come from this screen's button.
        if now.stopped && !self.was_stopped {
            self.on_estop(Some(voice));
        }
        self.was_stopped = now.stopped;
        for event in self.chat.as_ref().map(|chat| chat.poll()).unwrap_or_default() {
            self.hear_model(event, now);
        }
        // A stop among the calls comes first, and nothing after it.
        if self.acts.contains(&Act::EmergencyStop) {
            self.acts.clear();
            return self.acts.push(Act::EmergencyStop);
        }
        if let Some((id, done)) = self.encoding.as_mut().and_then(|(id, task)| Some((*id, task.try_take()?))) {
            self.encoding = None;
            self.see(id, done.unwrap_or_else(|e| Err(format!("{e:?}"))));
        }
        if let Turn::Sees { until, .. } = &mut self.turn {
            if now.at > *until.get_or_insert(now.at + PICTURE) {
                (self.capture, self.encoding) = (None, None);
                self.take_picture(Err("the camera gave none".into()));
            }
        }
        if let Some(text) = self.ears.tick(voice.is_speaking()) {
            if self.ask(&text, false, Some(voice)) {
                self.acts.push(tools::stand_still());
            }
        }
        let mute = if self.speaks { self.mouth.failed.as_deref() } else { Some("the operator has muted you") };
        self.runner.tick(&Now { mute, ..*now }, &mut self.acts);
        if self.turn == Turn::Acts {
            if let (Some(replies), Some(chat)) = (self.runner.take_replies(), &self.chat) {
                for (reply, is_error) in &replies {
                    self.log.add(Who::Tool, format!("{} {reply}", if *is_error { "✗" } else { "✓" }));
                }
                chat.answer(replies);
                self.turn = Turn::Thinks;
            }
        }
        self.mouth.tick(voice);
    }

    /// Where the model runs, or what is being done to reach it.
    pub fn status(&self, out: &mut String) {
        let route = self.chat.as_ref().and_then(|chat| chat.route());
        match (&self.turn, &self.chat, route) {
            (_, None, _) => out.push_str("Not used yet"),
            _ if !self.phase.is_empty() => out.push_str(&self.phase),
            (_, _, Some(route)) => out.push_str(&route),
            (Turn::None, ..) => out.push_str("No model found"),
            _ => out.push_str("Looking for a model…"),
        }
    }

    /// What the microphone and the turn are doing, in one line.
    pub fn doing(&self) -> &str {
        match (&self.turn, self.ears.mic) {
            _ if !self.ears.partial.is_empty() => &self.ears.partial,
            _ if self.ears.awaits() => "Understanding…",
            (_, Mic::Held) => "Listening: let go when you are done",
            (Turn::Sees { .. }, _) => "Looking…",
            (Turn::Thinks, _) => "Thinking…",
            (Turn::Acts, _) => "Acting…",
            (Turn::None, Mic::Open) => "Listening",
            (Turn::None, Mic::Off) => self.ears.trouble.as_deref().or(self.mouth.failed.as_deref()).unwrap_or("Hold Space to talk, or type"),
        }
    }

    /// Writes the conversation if it changed since the last time, and tells whether it did.
    pub fn take_log(&mut self, out: &mut String) -> bool {
        if !std::mem::take(&mut self.log.changed) {
            return false;
        }
        for (who, text) in &self.log.lines {
            out.push_str(match who {
                Who::Operator => "You:  ",
                Who::Duck => "Duck:  ",
                Who::Tool => "    ",
                Who::Note => "—  ",
            });
            out.push_str(text.trim_end());
            out.push_str(if *who == Who::Tool { "\n" } else { "\n\n" });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::SPEECH_RATE;
    use crate::test_alloc::measured;
    use crate::types::UiCmd;
    use fab_microduck::behavior::DuckMode;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Debug, PartialEq)]
    enum Told {
        Ask(String),
        Answer(Vec<bool>),
        Picture,
        Stop,
    }

    #[derive(Clone, Default)]
    struct Script(Rc<RefCell<(Vec<ChatEvent>, Vec<Told>)>>);

    impl Chat for Script {
        fn ask(&self, text: String) {
            self.0.borrow_mut().1.push(Told::Ask(text));
        }
        fn answer(&self, replies: Vec<Reply>) {
            self.0.borrow_mut().1.push(Told::Answer(replies.iter().map(|(_, is_error)| *is_error).collect()));
        }
        fn attach(&self, _: ToolImage) -> Result<(), String> {
            self.0.borrow_mut().1.push(Told::Picture);
            Ok(())
        }
        fn stop(&self) {
            let mut script = self.0.borrow_mut();
            script.0.clear();
            script.1.push(Told::Stop);
        }
        fn poll(&self) -> Vec<ChatEvent> {
            std::mem::take(&mut self.0.borrow_mut().0)
        }
        fn route(&self) -> Option<String> {
            Some("script".into())
        }
    }

    impl Script {
        fn says(&self, events: impl IntoIterator<Item = ChatEvent>) {
            self.0.borrow_mut().0.extend(events);
        }
        fn told(&self) -> Vec<Told> {
            std::mem::take(&mut self.0.borrow_mut().1)
        }
    }

    fn call(name: &str, args: &[(&str, &str)]) -> ChatEvent {
        ChatEvent::ToolCall { name: name.into(), args: args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect() }
    }

    fn done(tool_calls: usize) -> ChatEvent {
        ChatEvent::TurnDone { tool_calls, tokens: 0, secs: 0., context_used: 0, context_max: 0 }
    }

    /// A brain that does not speak: no engine is looked for.
    fn brain() -> (Brain, Script, DuckSnapshot, Voice) {
        let script = Script::default();
        let brain = Brain { chat: Some(Box::new(script.clone())), speaks: false, ..Brain::default() };
        let mut duck = DuckSnapshot::new(DuckSource::Sim);
        (duck.mode, duck.connected) = (DuckMode::Stand, true);
        (brain, script, duck, Voice::new().0)
    }

    fn now(at: f64, duck: &DuckSnapshot) -> Now<'_> {
        Now { at, duck, stopped: false, paused: false, hands: false, sees: true, mute: None }
    }

    #[test]
    fn a_question_leads_through_tools_to_an_answer() {
        let (mut brain, script, duck, mut voice) = brain();
        assert!(!brain.ask("  ", false, None) && !brain.is_busy());
        brain.ask("Come here", false, None);
        script.says([ChatEvent::Delta("On my ".into()), ChatEvent::Delta("way. ".into()), call("walk", &[("vx", "0.1"), ("duration_s", "1")]), call("walk", &[("vx", "NaN"), ("duration_s", "1")]), done(2)]);
        for frame in 0..80 {
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
        }
        assert_eq!(script.told(), [Told::Ask("Come here".into()), Told::Answer(vec![false, true])]);
        assert!(matches!(brain.acts.last(), Some(Act::Send(UiCmd::Drive(stick))) if stick.speeds == [0.; 3]));
        script.says([ChatEvent::Delta("Here I am".into()), done(0)]);
        brain.tick(&now(2., &duck), &mut voice);
        assert!(!brain.is_busy());
        let mut log = String::new();
        assert!(brain.take_log(&mut log));
        assert!(log.starts_with("You:  Come here\n\nDuck:  On my way.\n\n") && log.ends_with("Duck:  Here I am\n\n"), "{log}");
        assert!(!brain.take_log(&mut log));
        assert_eq!(measured(|| brain.tick(&now(3., &duck), &mut voice)), 0, "a resting brain costs nothing");
    }

    #[test]
    fn an_emergency_stop_ends_the_turn_the_walk_and_the_speech() {
        for by_button in [true, false] {
            let (mut brain, script, duck, mut voice) = brain();
            brain.ask("Dance", false, None);
            let walk = || call("walk", &[("vx", "0.2"), ("duration_s", "4")]);
            script.says([walk(), walk(), done(2)]);
            brain.tick(&now(0., &duck), &mut voice);
            assert!(matches!(brain.acts[..], [Act::Send(UiCmd::Drive(_))]));
            voice.speak_pcm(&[0.3; SPEECH_RATE as usize]);
            script.told();
            // What the model still sends is of the turn that has ended.
            script.says([walk(), done(1)]);
            if by_button {
                brain.on_estop(Some(&mut voice));
            }
            for frame in 1..100 {
                brain.tick(&Now { stopped: true, ..now(f64::from(frame) / 60., &duck) }, &mut voice);
                assert!(brain.acts.is_empty(), "{:?}", brain.acts);
            }
            assert_eq!(script.told(), [Told::Stop], "once");
            assert!(!brain.is_busy() && !voice.is_speaking());

            // It may still be asked, and still not move.
            brain.ask("Go on", false, None);
            script.says([walk(), call("duck_status", &[]), done(2)]);
            brain.tick(&Now { stopped: true, ..now(3., &duck) }, &mut voice);
            assert_eq!(script.told(), [Told::Ask("Go on".into()), Told::Answer(vec![true, false])]);
            assert!(brain.acts.is_empty());
        }
    }

    #[test]
    fn a_robot_that_was_away_does_not_go_on_with_the_turn() {
        // It is seen to be away, or was so for less than a frame.
        for seen in [true, false] {
            let (mut brain, script, mut duck, mut voice) = brain();
            (duck.source, duck.session) = (DuckSource::LiveLink, 1);
            assert!(!brain.follow(&duck, Some(&mut voice)));
            brain.ask("Look around", false, None);
            let moves = || [call("walk", &[("vx", "0.1"), ("duration_s", "4")]), call("look_head", &[("head_yaw", "0.5")]), call("run_skill", &[("skill", "stand_up")]), done(3)];
            script.says(moves());
            brain.tick(&now(0., &duck), &mut voice);
            assert!(matches!(brain.acts[..], [Act::Send(UiCmd::Drive(_))]));
            assert!(!brain.follow(&duck, Some(&mut voice)) && brain.is_busy(), "the same robot");
            // More of the turn is on its way, and what the operator said meanwhile.
            script.says(moves());
            brain.ears.await_text(5);
            script.told();
            if seen {
                duck.connected = false;
                assert!(brain.follow(&duck, Some(&mut voice)), "it walked");
            }
            (duck.connected, duck.session) = (true, 2);
            assert_eq!(brain.follow(&duck, Some(&mut voice)), !seen);
            assert!(!brain.is_busy() && !brain.ears.awaits());
            for frame in 1..100 {
                assert!(!brain.follow(&duck, Some(&mut voice)));
                brain.tick(&now(f64::from(frame) * 0.1, &duck), &mut voice);
                assert!(brain.acts.is_empty(), "{:?}", brain.acts);
            }
            assert_eq!(script.told(), [Told::Stop]);
        }
    }

    #[test]
    fn a_stop_by_the_model_comes_before_its_other_calls() {
        let (mut brain, script, duck, mut voice) = brain();
        brain.ask("Careful!", false, None);
        script.says([call("look_head", &[("head_yaw", "0.5")]), call("emergency_stop", &[]), call("walk", &[("vx", "0.2"), ("duration_s", "1")]), done(3)]);
        brain.tick(&now(0., &duck), &mut voice);
        assert_eq!(brain.acts, [Act::EmergencyStop]);
    }

    #[test]
    fn a_picture_goes_ahead_of_its_question_and_is_not_waited_for_forever() {
        let image = || ToolImage { label: "duck eye".into(), png: Arc::from([0u8; 4]) };
        let (mut brain, script, duck, mut voice) = brain();
        brain.ask("", true, None);
        assert_eq!((&brain.acts[..], brain.wants_picture()), (&[Act::Look][..], None));
        let id = brain.begin_capture();
        brain.see(id, Ok(image()));
        assert_eq!(script.told(), [Told::Picture, Told::Ask("What do you see?".into())]);
        assert!(brain.wants_picture().is_none());
        // The model looks by itself.
        script.says([call("look_camera", &[]), done(1)]);
        brain.tick(&now(1., &duck), &mut voice);
        let id = brain.begin_capture();
        assert_eq!(brain.wants_picture(), Some(id));
        brain.see(id, Ok(image()));
        brain.tick(&now(1.1, &duck), &mut voice);
        assert_eq!(script.told(), [Told::Picture, Told::Answer(vec![false])]);
        // Another question; no picture comes.
        brain.ask("And now?", true, None);
        brain.tick(&now(2., &duck), &mut voice);
        assert_eq!(script.told(), [Told::Stop]);
        brain.tick(&now(5.1, &duck), &mut voice);
        assert_eq!(script.told(), [Told::Ask("And now?".into())]);
        // That picture comes now, with another question already asked: it is not for that one.
        let late = brain.begin_capture();
        brain.ask("And here?", true, None);
        let id = brain.begin_capture();
        script.told();
        brain.see(late, Ok(image()));
        assert_eq!((script.told(), brain.wants_picture()), (vec![], Some(id)));
        // The operator switches the vision off while the right one is on its way.
        brain.sees = false;
        brain.see(id, Ok(image()));
        assert_eq!(script.told(), [Told::Ask("And here?".into())]);
        brain.sees = true;
        // Without leave to see, a question goes at once.
        brain.sees = false;
        brain.ask("Hello", true, None);
        assert_eq!(script.told(), [Told::Stop, Told::Ask("Hello".into())]);
    }

    #[test]
    fn a_muted_duck_says_so_and_waits_without_allocating() {
        let (mut brain, script, duck, mut voice) = brain();
        brain.ask("Sing", false, None);
        script.says([call("say", &[("text", "La")]), done(1)]);
        brain.tick(&now(0., &duck), &mut voice);
        assert_eq!(script.told(), [Told::Ask("Sing".into()), Told::Answer(vec![true])]);
        assert_eq!(measured(|| brain.tick(&now(1., &duck), &mut voice)), 0);
    }

    #[test]
    fn whole_sentences_are_spoken_as_they_come() {
        let (mut brain, ..) = brain();
        brain.unspoken = "It is 0.5 m away. Shall I…go? Yes".into();
        brain.speak(false);
        assert_eq!(brain.unspoken, " Yes");
        brain.speak(true);
        assert_eq!(brain.unspoken, "");
    }
}
