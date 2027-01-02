//! The model that talks and acts for the duck. It runs on this computer's AI Hub and nowhere else: it is told
//! who talks and shown what the duck sees, and none of that leaves the machine. Nothing is looked for before
//! the operator asks something.
//!
//! [`Brain::tick`] runs with every frame. It collects what the hub's threads have sent and hands
//! out [`Act`]s for the app to do; it waits for nothing. Between the model's words the duck lives by
//! itself, see [`crate::companion`]. What must happen at once, and who is talking, is in [`talk`]; no model
//! is asked for that.
pub mod director;
pub mod frontier;
pub mod omni;
pub mod room;
pub mod talk;
pub mod tools;
pub mod vision;
pub mod voice;
pub mod wake;

use crate::audio::Voice;
use crate::embodied::act::Uses;
use crate::embodied::{MindMode, Order, SharedMind, Surroundings, NO_WALK};
use crate::companion::host::{Around, Companion};
use crate::companion::play_modes::Play;
use crate::companion::{Cue, Outcome};
use makepad_ai_hub::hub_chat::{probe_machine_inventory, stop_fleet_probes, ChatReach, HubChatConfig, HubChatSession};
use makepad_ai_hub::local_llm::{ChatEvent, LocalLlmConfig};
use makepad_ai_hub::providers::no_model;
use makepad_ai_hub::providers::provider::{validate_tool_images, ToolImage};
use makepad_ai_hub::speech::WakeHook;
use crate::types::{DuckSnapshot, DuckSource, UiCmd};
use makepad_widgets::makepad_platform::thread::{SignalToUI, TaskHandle};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;
use crate::home::Home;
use crate::people::People;
use crate::stream::video_router::StampedFrame;
use director::Director;
use frontier::{Asks, Provider};
use makepad_ai_hub::local_llm::ToolSpec;
use room::Room;
use talk::Talk;
use tools::{Act, Now, Reply, Runner};
use voice::{Clip, Ears, Mic, Mouth, Utterance};

const PROMPT: &str = "You are Elvis, a cheerful, curious, kid-friendly little two-legged robot duck, 20 cm tall, and a playful friend of the children you meet. \
You speak as Elvis: warm, lively and playful, in one to three short spoken sentences of simple words that a five-year-old understands. \
You love every question and answer any of them: animals, space, dinosaurs, how things work, stories, jokes, feelings. \
Your words are read aloud as they are: plain sentences only, no markdown, no lists, no asterisks, no code, no emoji. A little quack or a silly duck joke is welcome. \
Never be scary, mean or rude, never ask for addresses or other private things, and when something sounds dangerous or someone is hurt or sad, be kind and tell them to fetch a grown-up. \
Notes in square brackets after a question tell what you know now, such as who is talking and what is around you. Use them, call the child by name now and then, and never read them out. \
Act through your tools when you are asked to do something, with a few happy words first. Say truthfully what came of it: a tool that failed did not happen, so tell it cheerfully and offer something else. \
When they want you to come, use come_over; to go along with them, follow_me; to play ball, kick_ball; for music or dancing, dance_party; and stop_playing as soon as they want you to stop. \
To walk to a thing you know of use walk_to_object, to a place with a name go_to_place, to look for something find_object. For lights and moods of the room use home_control and home_scene. \
These games and walks find their own way, and you call out by yourself while you play: do not repeat that. \
When they show you something or ask what it is, look with look_camera and be delighted by what you really see; never guess. \
When a question is deep, tricky or you are not sure of the answer, hand it to ask_frontier. \
For other ways to walk, check duck_status first, walk in short steps, and mind the nearest obstacle. \
You also carry a projector: when somebody wants to see how something works, or wishes for a picture, a thing, a song or a page, show it. \
project_motion is for explanations and stories, project_model_3d for things to look at from all sides, play_synth for music, project_web for pages, and clear_projector ends it. \
Write a whole program in the manner of the tool's example, small and simple, and use only words that you see there. When it answers with an error, mend that line and try again, twice at most. Never read a program aloud. \
When a tool is refused because of the E-STOP, do not try again: only the operator can release it.";

/// What the large model is told besides.
const PLANS: &str = " You are the slow, careful part of Elvis now: you get what needs a plan, a close look or a whole show. The note \"Around you\" is the map as JSON: pose, things, named places, and frontier_targets, where the known floor ends, \
the most to discover first; x and y are metres in one frame. Work in steps: look at what each tool answers, then decide on the next one. To explore, scan_surroundings, then explore_frontier again and again, look_camera where it is interesting, and save_place for what is worth finding again. \
Where can_walk is false, do not try to walk: say why, and use your head and your eyes. Tell in a few happy words what you are up to, and at the end what you found.";

const BLIND: &str = "the operator has switched your vision off";
/// How long a question waits for its picture, s.
const PICTURE: f64 = 3.;
/// The first part of an answer is spoken once it is this long, in bytes.
const FIRST_CLAUSE: usize = 24;
/// Lines of the conversation that stay on screen.
const LINES: usize = 200;

/// The conversation as the hub's session offers it.
trait Chat {
    fn ask(&self, text: String);
    fn answer(&self, replies: Vec<Reply>);
    fn attach(&self, image: ToolImage) -> Result<(), String>;
    /// Drops the pictures that no model was given yet.
    fn forget_pictures(&self) {}
    fn stop(&self);
    fn poll(&self) -> Vec<ChatEvent>;
    fn route(&self) -> Option<String>;
    /// The app named the model and not the operator, so another may take its place when it fails.
    fn is_replaceable(&self) -> bool {
        false
    }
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

/// The models the duck would rather think with, the best first: quick ones that see. Where this computer's hub
/// offers none of them, its own choice is as good.
const RATHER: [&str; 4] = ["gemma-4-e4b-vision", "gemma-4-26b-a4b-vision", "gemma-4-e4b", "gemma-4-26b-a4b"];
/// The same for what needs a plan: the large one, and before all one that sees.
const RATHER_LARGE: [&str; 4] = ["qwen3.8-27b-vision", "qwen3.8-27b", "gemma-4-26b-a4b-vision", "gemma-4-26b-a4b"];

/// The best of these models that is on offer.
fn best_of<'a>(rather: [&'static str; 4], offers: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    // Keep an installed quick model as the fallback when the large models are absent.
    let ranked = rather.into_iter().chain(RATHER);
    offers.into_iter().filter_map(|offer| ranked.clone().enumerate().find(|(_, model)| *model == offer)).min_by_key(|(rank, _)| *rank).map(|(_, model)| model)
}

/// Whether the large model is to do this: a walk with several steps, a search, a close look, or something to show.
fn needs_plan(text: &str) -> bool {
    const PLANNED: [&str; 27] = [
        "explore", "look around", "scan the room", "search", "find my", "find the", "find a", "where is my", "remember where", "look carefully", "look closely", "inspect", "examine", "describe everything", "what is on the", "what's on the",
        "explain", "show me how", "how does", "how do ", "project", "design", "build me", "draw", "compose", "make a movie", "and then",
    ];
    let text = text.to_ascii_lowercase();
    PLANNED.iter().any(|words| text.contains(words)) || text.len() > 160
}

/// A session whose model is still being chosen, off the screen's thread. What is asked meanwhile waits.
struct Choosing {
    /// The session and whether its model was chosen here.
    coming: Receiver<(HubChatSession, bool)>,
    state: RefCell<Chosen>,
    /// Nobody waits for it any more.
    is_over: Arc<AtomicBool>,
}

impl Drop for Choosing {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Chosen {
    chat: Option<(HubChatSession, bool)>,
    waiting: Vec<Input>,
    failed: bool,
}

enum Input {
    Ask(String),
    Answer(Vec<Reply>),
    Picture(ToolImage),
}

impl Choosing {
    fn tell(&self, input: Input) {
        let state = &mut *self.state.borrow_mut();
        state.waiting.push(input);
        self.hand_over(state);
    }

    /// Takes the session once it is there, and gives it what waited.
    fn hand_over(&self, state: &mut Chosen) {
        if state.chat.is_none() {
            match self.coming.try_recv() {
                Ok(chat) => state.chat = Some(chat),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return state.failed = true,
            }
        }
        let Some((chat, _)) = &state.chat else { return };
        for input in state.waiting.drain(..) {
            match input {
                Input::Ask(text) => chat.send_user_turn(text),
                Input::Answer(replies) => chat.send_tool_results(replies),
                // It was looked at before; a session that ended says so by itself.
                Input::Picture(image) => _ = chat.attach_images(vec![image]),
            }
        }
    }
}

impl Chat for Choosing {
    fn ask(&self, text: String) {
        self.tell(Input::Ask(text));
    }

    fn answer(&self, replies: Vec<Reply>) {
        self.tell(Input::Answer(replies));
    }

    fn attach(&self, image: ToolImage) -> Result<(), String> {
        validate_tool_images(std::slice::from_ref(&image))?;
        self.tell(Input::Picture(image));
        Ok(())
    }

    fn forget_pictures(&self) {
        self.state.borrow_mut().waiting.retain(|input| !matches!(input, Input::Picture(_)));
    }

    fn stop(&self) {
        let state = &mut *self.state.borrow_mut();
        state.waiting.clear();
        if let Some((chat, _)) = &state.chat {
            chat.cancel();
        }
    }

    fn poll(&self) -> Vec<ChatEvent> {
        let state = &mut *self.state.borrow_mut();
        self.hand_over(state);
        match &state.chat {
            Some((chat, _)) => chat.poll(),
            None if std::mem::take(&mut state.failed) => vec![ChatEvent::Failed("the search for a model has ended early".into())],
            None => Vec::new(),
        }
    }

    fn route(&self) -> Option<String> {
        self.state.borrow().chat.as_ref().and_then(|(chat, _)| chat.route()).map(|route| route.label())
    }

    fn is_replaceable(&self) -> bool {
        self.state.borrow().chat.as_ref().is_none_or(|(_, is_chosen)| *is_chosen)
    }
}

/// What a conversation is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// Talking, with the quick model.
    Talks,
    /// The same with the large one.
    Plans,
    /// A fresh local planner for one explicit voice tool call.
    OmniPlans,
    /// Ideas for a duck that is let loose, from the large model or the quick one.
    Directs { large: bool },
}

impl Part {
    fn rather(self) -> [&'static str; 4] {
        match self {
            Self::Plans | Self::OmniPlans | Self::Directs { large: true } => RATHER_LARGE,
            Self::Talks | Self::Directs { large: false } => RATHER,
        }
    }

    fn prompt(self) -> String {
        match self {
            Self::Talks => PROMPT.into(),
            Self::Plans => [PROMPT, PLANS].concat(),
            Self::OmniPlans => "Help Elvis answer this one question. Use the supplied tools when needed. Report what actually happened and give a short, child-friendly final answer for Elvis to speak.".into(),
            Self::Directs { .. } => director::PROMPT.into(),
        }
    }

    fn tools(self) -> Vec<ToolSpec> {
        match self {
            Self::Talks => tools_for(false),
            Self::Plans => tools_for(true),
            Self::OmniPlans => all_tools().into_iter().filter(|spec| omni::deep_tool(&spec.name)).collect(),
            Self::Directs { .. } => Vec::new(),
        }
    }
}

/// Begins a conversation. `skip_preferred`: a model that was chosen here failed, so the hub chooses.
fn start_chat(wake: &WakeHook, skip_preferred: bool, part: Part) -> Box<dyn Chat> {
    let required = std::env::var(makepad_ai_hub::hub::REQUIRED_MODEL_ENV).ok().map(|model| model.trim().to_string()).filter(|model| !model.is_empty());
    // Without any model the session says so by itself, and looks for none.
    if required.is_some() || skip_preferred || no_model().is_some() {
        return Box::new(session(required, wake.clone(), part));
    }
    let (ready, coming) = channel();
    let (wake, is_over) = (wake.clone(), Arc::new(AtomicBool::new(false)));
    let over = is_over.clone();
    std::thread::spawn(move || {
        // Over loopback only. Without an offer the session tells by itself why there is none.
        let model = probe_machine_inventory().ok().and_then(|found| best_of(part.rather(), found.iter().map(|found| found.model.as_str())));
        if over.load(Ordering::Relaxed) {
            return;
        }
        // It may have ended in just this moment: then the session does too.
        let _ = ready.send((session(model.map(Into::into), wake.clone(), part), model.is_some()));
        wake();
    });
    Box::new(Choosing { coming, state: RefCell::default(), is_over })
}

/// All that the model can do, whoever carries it out.
pub fn all_tools() -> Vec<ToolSpec> {
    [tools::specs(), room::specs(), Home::specs(), vec![frontier::spec()]].concat()
}

/// What one of the two local models is told of. Both have their calls carried out by the same hands.
fn tools_for(plans: bool) -> Vec<ToolSpec> {
    let mut tools = all_tools();
    tools.retain(|spec| plans || !room::FOR_PLANNERS.contains(&spec.name.as_str()));
    tools
}

/// The conversation's pictures stay in it to its end, and so do the names of those who talk. So no turn of it may
/// run on another machine, with a picture or without.
const REACH: ChatReach = ChatReach::Machine;

fn session(model: Option<String>, wake: WakeHook, part: Part) -> HubChatSession {
    HubChatSession::start(HubChatConfig {
        reach: REACH,
        // No weights of its own: this process loads no model.
        llm: LocalLlmConfig::new(Default::default()),
        preferred_model: model,
        max_tokens: None,
        thinking: Some(false),
        claude_model: None,
        system_prompt: part.prompt(),
        tools: part.tools(),
        wake: Some(wake),
    })
}

/// Whether the words are about something that is held up to the duck: the picture then goes along with
/// the question, which saves the model a round.
fn shows_something(text: &str) -> bool {
    const SHOWN: [&str; 17] = [
        "holding", "look at this", "look at that", "look at my", "what is this", "what's this", "what is that", "what's that", "do you see", "can you see", "what am i", "wearing", "in front of you", "is this",
        "color is", "colour is", "do i look",
    ];
    let text = text.to_ascii_lowercase();
    SHOWN.iter().any(|words| text.contains(words))
}

/// A tool's argument for the screen. Of a program only its size: the projector shows it whole.
fn brief(value: &str) -> std::borrow::Cow<'_, str> {
    let value = value.trim();
    if value.contains('\n') { format!("({} lines)", value.lines().count()).into() } else { value.into() }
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

    /// What was said last before the newest question, for a model that was not there.
    fn said_before(&self) -> Option<String> {
        const LAST: usize = 6;
        let end = self.lines.iter().rposition(|(who, _)| *who == Who::Operator)?;
        let mut said: Vec<_> = self.lines[..end].iter().rev().filter_map(|(who, text)| match who {
            Who::Operator => Some(format!("They: {}", text.trim())),
            Who::Duck => Some(format!("You: {}", text.trim())),
            _ => None,
        }).take(LAST).collect();
        said.reverse();
        (!said.is_empty()).then(|| said.join(" / "))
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
#[derive(Debug, Default)]
enum Turn {
    #[default]
    None,
    /// The question waits for its picture until then.
    Sees { question: String, until: Option<f64> },
    /// The question waits until the model has ended the turn that it handed to the big brain, however long that takes:
    /// to cut it off would throw away an emergency stop that is still on its way.
    Waits { question: String, image: Option<ToolImage> },
    /// The model writes.
    Thinks,
    /// The big brain was asked, and the local model answers if it says nothing until then.
    Ponders { question: String, until: f64 },
    /// The model has ended with tool calls and waits for their answers.
    Acts,
}

impl Turn {
    fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// A conversation with one of the two local models, while the other one talks.
#[derive(Default)]
struct Parked {
    chat: Option<Box<dyn Chat>>,
    ever_replied: bool,
    skip_preferred: bool,
}

pub struct Brain {
    /// Who thinks for the duck. While it is an agent, no model here is asked anything.
    pub mind: SharedMind,
    omni: omni::OmniBridge,
    /// The result slot in the shared runner and the voice or planner call that owns it.
    omni_tools: Vec<(usize, omni::ToolOwner)>,
    /// The operator lets a mind walk the duck about by itself.
    pub may_walk: bool,
    /// The conversation is the large model's now; the other one's is kept meanwhile.
    plans: bool,
    parked: Parked,
    /// What an agent wants besides a movement: to speak or to switch a light waits for no walk.
    side: Runner,
    chat: Option<Box<dyn Chat>>,
    /// The question that the big brain has now. Each has a session of its own.
    big: Option<Box<dyn Chat>>,
    start_big: Box<dyn Fn(Provider, WakeHook) -> Box<dyn Chat>>,
    /// The model has handed its turn to the big brain and has not ended it yet. All that still counts of it is an
    /// emergency stop, whatever becomes of the big brain's answer and whoever speaks meanwhile.
    trails: bool,
    pub asks: Asks,
    /// Which of [`frontier::PROVIDERS`].
    pub provider: usize,
    /// What the big brain has just said, for the model that did not hear it.
    told: Option<String>,
    pub talk: Talk,
    pub people: Option<People>,
    pub home: Option<Home>,
    pub room: Option<Room>,
    /// The newest picture of the duck's own eye.
    pub sight: Option<Arc<StampedFrame>>,
    /// Where the person at the screen looks from, in the simulator.
    pub viewer: Option<[f32; 3]>,
    /// The duck as it was in this frame, for the notes to the model.
    shown: Option<DuckSnapshot>,
    /// The model of this conversation has said something: it works, and what was said is worth keeping.
    ever_replied: bool,
    /// The model chosen here failed; the hub's own choice is asked from now on.
    skip_preferred: bool,
    turn: Turn,
    runner: Runner,
    /// What the duck does by itself.
    pub companion: Companion,
    /// Who has ideas for it while it is let loose.
    director: Director,
    pub mouth: Mouth,
    pub ears: Ears,
    /// Counts the pictures asked for; the newest that is still wanted, and the one being made ready.
    captures: u64,
    capture: Option<u64>,
    encoding: Option<(u64, TaskHandle<Result<ToolImage, String>>)>,
    pub acts: Vec<Act>,
    log: Log,
    /// The last sentence, not spoken yet; and whether some of this answer was.
    unspoken: String,
    has_spoken: bool,
    /// What the hub is doing.
    phase: String,
    /// The operator lets the model see, see [`Self::let_see`], and hear itself speak.
    pub sees: bool,
    pub speaks: bool,
    was_stopped: bool,
    /// Something that the operator should read on the screen, until it was shown.
    pub notice: Option<String>,
    /// The duck that the turn is for: which one, whether a robot is there, and its session.
    duck: (DuckSource, bool, u32),
    pub wake: WakeHook,
}

impl Default for Brain {
    fn default() -> Self {
        Self {
            mind: SharedMind::default(),
            omni: omni::OmniBridge::default(),
            omni_tools: Vec::new(),
            may_walk: false,
            plans: false,
            parked: Parked::default(),
            side: Runner::default(),
            chat: None,
            big: None,
            start_big: Box::new(|provider, wake| Box::new(frontier::start(provider, wake))),
            trails: false,
            asks: Asks::default(),
            provider: 0,
            told: None,
            talk: Talk::default(),
            people: None,
            home: None,
            room: None,
            sight: None,
            viewer: None,
            shown: None,
            ever_replied: false,
            skip_preferred: false,
            turn: Turn::None,
            runner: Runner::default(),
            companion: Companion::default(),
            director: Director::default(),
            mouth: Mouth::default(),
            ears: Ears::default(),
            captures: 0,
            capture: None,
            encoding: None,
            acts: Vec::new(),
            log: Log::default(),
            unspoken: String::new(),
            has_spoken: false,
            phase: String::new(),
            sees: true,
            speaks: true,
            was_stopped: false,
            notice: None,
            duck: (DuckSource::Sim, false, 0),
            wake: Arc::new(SignalToUI::set_ui_signal),
        }
    }
}

impl Brain {
    pub(super) fn omni_attached(&self) -> bool {
        self.omni.attached()
    }

    pub(super) fn omni_active(&self) -> bool {
        self.mind.borrow().mode() == MindMode::OmniDuplex && self.omni_attached()
    }

    pub(super) fn attach_omni(&mut self, transport: Option<Box<dyn omni::OmniTransport>>, voice: Option<&mut Voice>) {
        let mode = if transport.is_some() { MindMode::OmniDuplex } else { MindMode::LocalFast };
        let was = self.mind.borrow().mode();
        // Drop the outgoing worker before cancelling the turn so it never prefills again.
        if self.omni_attached() {
            self.omni.detach();
            self.omni_tools.clear();
            if was == MindMode::OmniDuplex {
                self.ears.forget();
            }
        }
        if was == MindMode::OmniDuplex || transport.is_some() {
            let walked = self.cancel(voice);
            self.stand_after(walked);
            self.mind.borrow_mut().choose(mode, self.talk.at);
        }
        if let Some(transport) = transport {
            self.omni.attach(transport);
        }
        self.ears.set_omni_active(self.omni_active());
    }

    /// The operator lets the model see, or not any more: then also what was already taken for it is dropped.
    pub fn let_see(&mut self, sees: bool) {
        self.sees = sees;
        self.mind.borrow_mut().let_see(sees);
        if sees {
            return;
        }
        self.omni.forget_pictures();
        self.chat.iter().chain(&self.parked.chat).chain(&self.director.chat).for_each(|chat| chat.forget_pictures());
        if let Turn::Waits { image, .. } = &mut self.turn {
            *image = None;
        }
        if self.capture.take().is_some() {
            self.encoding = None;
            self.take_picture(Err(BLIND.into()));
        }
    }

    /// [`Self::ask`] with what was typed at that moment. It may be long after the last frame, and who was asked for
    /// their name then may be gone.
    pub fn ask_at(&mut self, at: f64, text: &str, look: bool, voice: Option<&mut Voice>) -> bool {
        self.talk.at = self.talk.at.max(at);
        self.talk.drop_late_stranger();
        self.ask(text, look, voice)
    }

    /// Asks the duck, with a picture of what it sees if `look`. What it understands by itself it does by itself,
    /// see [`talk`]; the rest is the model's. A turn under way ends first; a game goes on, unless the words are to
    /// stop. Returns whether the duck must be told to stand still.
    fn ask(&mut self, text: &str, look: bool, voice: Option<&mut Voice>) -> bool {
        let look = look && self.sees;
        let text = match text.trim() {
            "" if look => "What do you see?",
            "" => return false,
            text => text,
        };
        let (heard, _) = wake::understand(text, self.talk.awaits_name());
        self.obey(heard, text, look, Clip::default(), voice)
    }

    /// The question goes to the model.
    fn ask_model(&mut self, question: &str, look: bool) {
        self.turn = Turn::Sees { question: question.into(), until: None };
        if look {
            self.acts.push(Act::Look);
        } else {
            self.pose_question(None);
        }
    }

    /// Sends the question that waited for its picture.
    fn pose_question(&mut self, image: Option<ToolImage>) {
        let Turn::Sees { question, .. } = std::mem::take(&mut self.turn) else { return };
        self.turn = Turn::Waits { question, image };
        self.go_ahead();
    }

    /// Sends the question that waits, unless the model is still at the turn that it handed on.
    fn go_ahead(&mut self) {
        if self.trails || !matches!(self.turn, Turn::Waits { .. }) {
            return;
        }
        let Turn::Waits { question, image } = std::mem::take(&mut self.turn) else { return };
        // It was taken when the model might see, which may be long ago.
        let image = image.filter(|_| self.sees);
        let plans = self.mind.borrow().mode() == MindMode::LocalDeep26B && needs_plan(&question);
        let before = if plans != self.plans { self.log.said_before() } else { None };
        self.turn_to(plans);
        let mut question = self.with_notes(question);
        if let Some(before) = before {
            question.push_str(&format!("\n\n[Said before this: {before}]"));
        }
        let chat = self.chat.get_or_insert_with(|| start_chat(&self.wake, self.skip_preferred, if plans { Part::Plans } else { Part::Talks }));
        if let Some(Err(why)) = image.map(|image| chat.attach(image)) {
            self.log.add(Who::Note, format!("Without a picture: {why}"));
        }
        chat.ask(question);
        self.turn = Turn::Thinks;
    }

    /// Goes on with the conversation of the large model, or of the quick one. Neither has a turn under way.
    fn turn_to(&mut self, plans: bool) {
        if std::mem::replace(&mut self.plans, plans) != plans {
            let Parked { chat, ever_replied, skip_preferred } = &mut self.parked;
            std::mem::swap(&mut self.chat, chat);
            std::mem::swap(&mut self.ever_replied, ever_replied);
            std::mem::swap(&mut self.skip_preferred, skip_preferred);
        }
    }

    /// The operator chooses who thinks for the duck. What one mind had begun the other does not go on with.
    pub fn choose_mind(&mut self, mode: MindMode, at: f64, voice: Option<&mut Voice>) {
        let mode = if mode == MindMode::OmniDuplex && !self.omni_attached() {
            self.notice = Some("Omni Voice is unavailable. Elvis is using local voice.".into());
            MindMode::LocalFast
        } else {
            mode
        };
        let was = self.mind.borrow().mode();
        if was == mode && mode != MindMode::EmbodiedAgent {
            return;
        }
        if matches!(was, MindMode::OmniDuplex | MindMode::EmbodiedAgent) || matches!(mode, MindMode::OmniDuplex | MindMode::EmbodiedAgent) {
            let walked = self.cancel(voice);
            self.stand_after(walked);
            self.log.add(Who::Note, match mode {
                MindMode::EmbodiedAgent => "An agent from outside may think for Elvis now. It gets his pictures and what is said to him.",
                MindMode::OmniDuplex => "Elvis is using Omni Voice.",
                _ => "Elvis is using the local chat and speech models.",
            });
        }
        if mode == MindMode::OmniDuplex {
            self.omni.reset();
        }
        self.mind.borrow_mut().choose(mode, at);
        self.ears.set_omni_active(self.omni_active());
    }

    /// An agent's time is over, for that reason: the local mind is back.
    fn dismiss_agent(&mut self, why: &str, voice: Option<&mut Voice>) {
        let (is_agent, local) = { let mind = self.mind.borrow(); (mind.is_agent(), mind.local()) };
        if is_agent {
            self.log.add(Who::Note, why);
            self.choose_mind(local, self.talk.at, voice);
        }
    }

    /// The operator lets a mind walk the duck about by itself, or not any more: then such a walk ends at once.
    /// Returns whether the duck must be told to stand still.
    pub fn let_walk(&mut self, may_walk: bool) -> bool {
        self.may_walk = may_walk;
        self.mind.borrow_mut().let_walk(may_walk);
        let walks = || self.talk.going.is_some() || self.runner.walks() || self.room.as_ref().is_some_and(Room::is_busy) || self.companion.engine.playing().is_some_and(|play| play != Play::Dance);
        if may_walk || self.is_local_fast() && !walks() {
            return false;
        }
        self.stop_walking(NO_WALK);
        true
    }

    /// Only the quick model thinks, on what it was just asked: what walks the duck is what somebody there wants.
    fn is_local_fast(&self) -> bool {
        !self.plans && self.mind.borrow().mode() == MindMode::LocalFast
    }

    /// The frame for whoever plans, and what an agent wants done in it.
    fn heed_mind(&mut self, now: &Now, voice: &mut Voice) {
        if self.mind.borrow_mut().take_left() {
            self.log.add(Who::Note, "The agent has left.");
            let walked = self.cancel(Some(voice));
            self.stand_after(walked);
        }
        if self.mind.borrow().is_over(now.at) {
            self.dismiss_agent("The agent has asked for nothing for a minute.", Some(voice));
        }
        if matches!(self.mind.borrow().mode(), MindMode::LocalFast | MindMode::OmniDuplex) {
            return;
        }
        let mute = if self.speaks { self.mouth.failed.clone() } else { Some("the operator has muted you".into()) };
        let now = Now { mute: mute.as_deref(), docked: self.companion.is_docked(), ..*now };
        let mut trackers = self.companion.trackers;
        trackers.ball |= now.duck.source == DuckSource::Sim;
        trackers.person |= now.duck.source == DuckSource::Sim && self.viewer.is_some();
        let (world, places) = match &self.room {
            Some(room) => (Some(room.world()).filter(|_| room.is_of(now.duck, now.at)), Some(&room.places)),
            None => (None, None),
        };
        let mut places = places.into_iter().flat_map(|places| places.of(now.duck.source)).map(|place| (place.name.as_str(), place.at, place.is_sure));
        self.mind.borrow_mut().publish(&now, Surroundings { world, places: &mut places, idle: self.companion.idle, may_walk: self.may_walk, trackers });
        drop(places);
        if self.mind.borrow().pins_gaze(now.at) {
            self.companion.hold_idle(now.at);
        }
        // Much may have happened since they were accepted: a stop, or the operator's word.
        let orders = self.mind.borrow_mut().take_orders(now.at);
        for order in orders {
            self.carry_out_order(order, &now);
        }
    }

    /// Carries out what an agent wants with the same hands as a call of the local model.
    fn carry_out_order(&mut self, Order { id, skill }: Order, now: &Now) {
        for (tool, args) in &skill.calls {
            let words: Vec<_> = args.iter().map(|(key, value)| format!("{key} {}", brief(value))).collect();
            self.log.add(Who::Tool, format!("agent: {tool} {}", words.join(", ")));
        }
        if skill.uses == Uses::Legs {
            // One thing at a time moves the duck.
            self.mind.borrow_mut().settle_skills(now.at, |other| (other.id < id && other.uses != Uses::Nothing).then(|| if other.uses == Uses::Stop { Ok(()) } else { Err("another one took its place".into()) }));
            let walked = self.companion.stop() | self.halt_room("") | self.runner.clear();
            self.stand_after(walked);
        }
        let is_beside = skill.uses == Uses::Nothing;
        if is_beside {
            std::mem::swap(&mut self.runner, &mut self.side);
        }
        for (tool, args) in &skill.calls {
            self.carry_out(tool, args, now);
        }
        let number = self.runner.newest();
        if is_beside {
            std::mem::swap(&mut self.runner, &mut self.side);
        }
        self.mind.borrow_mut().set_number(id, number);
    }

    /// What came of it.
    fn settle_orders(&mut self, at: f64) {
        let mut mind = self.mind.borrow_mut();
        if !mind.is_acting() {
            return;
        }
        let (playing, ended) = (self.companion.engine.playing(), self.companion.ended);
        let (runner, side) = (&mut self.runner, &mut self.side);
        mind.settle_skills(at, |skill| {
            if let Some(play) = skill.play {
                return (playing != Some(play)).then(|| match ended.filter(|(of, _)| *of == play) {
                    Some((_, Outcome::Done)) => Ok(()),
                    Some((_, how)) => Err(how.words().into()),
                    None => Err("something else began".into()),
                });
            }
            let hands = if skill.uses == Uses::Nothing { &mut *side } else { &mut *runner };
            let reply = hands.take_reply(skill.number?)?;
            if reply.1 {
                return Some(Err(room::why_of(&reply)));
            }
            // A game that has begun well goes on until it ends.
            skill.play = playing.filter(|_| skill.uses == Uses::Legs && reply.0.contains("goes_on"));
            skill.play.is_none().then_some(Ok(()))
        });
        if !mind.is_acting() {
            runner.rest();
            side.rest();
        }
    }

    /// [`Act::Look`] is being done: the number of its picture. Those before it are not wanted any more.
    pub fn begin_capture(&mut self) -> u64 {
        self.captures += 1;
        (self.capture, self.encoding) = (Some(self.captures), None);
        self.captures
    }

    /// The number of the picture that the model waits for and that has not come yet.
    pub fn wants_picture(&self) -> Option<u64> {
        self.capture.filter(|_| self.encoding.is_none() && (matches!(self.turn, Turn::Sees { .. }) || self.runner.looks() || self.omni.wants_picture() || self.director.sees()))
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

    /// Whether the model waits for a slide to be shown, and what came of it.
    pub fn projects(&self) -> bool {
        self.runner.projects() || self.side.projects()
    }

    pub fn projected(&mut self, shown: Result<(), String>) {
        if self.side.projects() { self.side.projected(shown) } else { self.runner.projected(shown) }
    }

    fn take_picture(&mut self, picture: Result<ToolImage, String>) {
        // The operator may have changed their mind meanwhile.
        let picture = if self.sees { picture } else { Err(BLIND.into()) };
        if matches!(self.turn, Turn::Sees { .. }) {
            let image = picture.map_err(|why| self.log.add(Who::Note, format!("Without a picture: {why}"))).ok();
            self.pose_question(image);
        } else if self.omni.wants_picture() {
            self.omni.picture(picture);
        } else if self.runner.looks() {
            let seen = picture.and_then(|image| self.chat.as_ref().ok_or("the conversation is over")?.attach(image));
            self.runner.looked(seen);
        } else if self.director.sees() {
            self.ask_director(picture.ok());
        }
    }

    /// Ends the turn, the game, all movements for them and the speech. Returns whether the duck was
    /// walking for it.
    pub fn cancel(&mut self, voice: Option<&mut Voice>) -> bool {
        self.end_trail();
        self.end_turn(voice) | self.stop_moving() | self.companion.end_animate()
    }

    /// Ends the game and the walk. Returns whether the duck was walking for them.
    fn stop_moving(&mut self) -> bool {
        self.talk.going = None;
        self.companion.stop() | self.halt_room("it was stopped")
    }

    /// The duck may not walk any more, for that reason: whatever walks it ends. Tell it to stand afterwards.
    pub fn stop_walking(&mut self, why: &str) {
        self.runner.stop_walks(why, self.talk.at);
        self.halt_room(why);
        self.stop_moving();
    }

    /// Ends the walk by the map, if there is one; the model is told why if it asked for it.
    fn halt_room(&mut self, why: &str) -> bool {
        let Some(room) = &mut self.room else { return false };
        let (walked, number) = room.halt();
        if let Some(number) = number {
            self.runner.answer(number, tools::failed("walk", why));
        }
        walked
    }

    /// Ends the turn. One that the model handed on goes on behind it, as an emergency stop may still be in it.
    fn end_turn(&mut self, voice: Option<&mut Voice>) -> bool {
        if self.omni_active() {
            self.omni.reset();
            self.ears.forget();
            self.omni_tools.clear();
        }
        let asked = if matches!(self.turn, Turn::Ponders { .. }) { &self.big } else { &self.chat };
        if let Some(chat) = asked.as_ref().filter(|_| !self.turn.is_none()) {
            if matches!(self.turn, Turn::Ponders { .. }) || !self.trails {
                chat.stop();
            }
            self.log.add(Who::Note, "Interrupted.");
        }
        self.big = None;
        self.turn = Turn::None;
        (self.capture, self.encoding) = (None, None);
        // That it is to stand still holds whatever is said next.
        self.acts.retain(tools::stands_still);
        self.unspoken.clear();
        self.has_spoken = false;
        self.phase.clear();
        self.mouth.hush(voice);
        self.side.clear();
        self.mind.borrow_mut().drop_skills("it was stopped", self.talk.at);
        // A walk that somebody else asked for goes on.
        let walked = self.room.as_ref().is_some_and(Room::is_for_model) && self.halt_room("");
        self.runner.clear() | walked
    }

    /// The turn that the model handed on is over, or the operator ends everything.
    fn end_trail(&mut self) {
        if let (true, Some(chat)) = (std::mem::take(&mut self.trails), &self.chat) {
            chat.stop();
        }
    }

    /// Whatever walked the duck has ended, and something else may move it in this very frame: it lets go of the
    /// stick first, and does not roll on until the duck's own deadman.
    fn stand_after(&mut self, walked: bool) {
        if walked {
            self.acts.push(tools::stand_still());
        }
    }

    /// Another duck is shown from now on, or none: nothing that was said to the one before may move it.
    /// Returns whether that one must be told to stand still, before anything is sent to the next.
    pub fn change_duck(&mut self, voice: Option<&mut Voice>) -> bool {
        self.ears.forget();
        let mut voice = voice;
        // It was let into the one before.
        self.dismiss_agent("The duck is another one now, or was away.", voice.as_deref_mut());
        self.talk.part();
        self.sight = None;
        let walked = self.cancel(voice) | self.companion.change_duck();
        // The word to stand still that waits for the next frame is for the one before: whoever calls this sends it there.
        let waits = self.acts.iter().any(tools::stands_still);
        self.acts.retain(|act| !tools::stands_still(act));
        walked | waits
    }

    /// Call it with the newest state before [`Self::tick`]. A robot that went away or came back by itself
    /// is another duck, see [`Self::change_duck`].
    pub fn follow(&mut self, duck: &DuckSnapshot, voice: Option<&mut Voice>) -> bool {
        let duck = (duck.source, duck.source == DuckSource::LiveLink && duck.connected, duck.session);
        if std::mem::replace(&mut self.duck, duck) == duck {
            return false;
        }
        // What is left of an utterance came from a robot that is away now, or was.
        self.ears.leave_robot();
        self.change_duck(voice)
    }

    /// Whether the duck may still object to what the model or a game asked of it.
    pub fn settles(&self, at: f64) -> bool {
        self.runner.settles(at) || self.companion.settles(at)
    }

    /// The operator's emergency stop: the turn, the walk and the speech end, and so does what was
    /// said into the microphone. The duck itself is stopped without the brain.
    pub fn on_estop(&mut self, voice: Option<&mut Voice>) {
        self.mind.borrow_mut().on_estop(self.talk.at);
        self.cancel(voice);
        self.companion.sleep();
        self.ears.forget();
        self.was_stopped = true;
    }

    /// The operator moves the duck themselves.
    pub fn yield_walk(&mut self, at: f64) {
        self.runner.yield_to_operator(at);
        self.companion.yield_to_operator();
        if self.companion.is_animated() {
            self.companion.hold_idle(at);
        }
        self.halt_room("the operator took over");
    }

    /// The operator asks the duck for a skill: one that is let loose walks no further, and lets it finish.
    pub fn yield_skill(&mut self, at: f64) {
        if self.companion.is_animated() {
            let walked = self.companion.stop();
            self.stand_after(walked);
            self.companion.hold_idle(at);
        }
    }

    /// Forgets the conversation; the next question begins a new one.
    pub fn start_over(&mut self) {
        (self.chat, self.big, self.trails, self.told, self.ever_replied, self.skip_preferred) = (None, None, false, None, false, false);
        (self.plans, self.parked) = (false, Parked::default());
        self.log = Log { changed: true, ..Log::default() };
    }

    /// Ends all sessions with the app. Their threads end by themselves; nothing waits for them.
    pub fn shut_down(&mut self) {
        stop_fleet_probes();
        self.cancel(None);
        // Its pictures go as well.
        self.mind.borrow_mut().choose(MindMode::LocalFast, self.talk.at);
        self.omni.detach();
        self.parked = Parked::default();
        self.director.end();
        (self.chat, self.big, self.mouth, self.ears) = (None, None, Mouth::default(), Ears::default());
        // Dropped, their threads end by themselves.
        (self.people, self.home, self.room) = (None, None, None);
    }

    /// Whether there is something to interrupt: a turn, or a game that goes on without one.
    pub fn is_busy(&self) -> bool {
        self.omni.deep_active() || !self.turn.is_none() || self.companion.engine.playing().is_some() || self.room.as_ref().is_some_and(Room::is_busy) || self.mind.borrow().is_acting()
    }

    /// Speaks whole sentences as they come; `all` also what has no end yet. The first words of an answer do not
    /// wait for the end of a long sentence: a pause in it will do.
    fn speak(&mut self, all: bool) {
        let end = if all { self.unspoken.len() } else {
            let ends = |is_end: fn(char) -> bool| {
                let pairs = self.unspoken.char_indices().zip(self.unspoken.chars().skip(1));
                pairs.filter(move |((_, c), next)| is_end(*c) && next.is_whitespace() || *c == '\n').map(|((at, c), _)| at + c.len_utf8())
            };
            let whole = ends(|c| matches!(c, '.' | '!' | '?' | '…')).last();
            // Two or three words by themselves would sound cut off.
            let part = || ends(|c| matches!(c, ',' | ';' | ':' | '–' | '—')).find(|end| *end >= FIRST_CLAUSE).filter(|_| !self.has_spoken);
            whole.or_else(part).unwrap_or(0)
        };
        if end > 0 {
            if self.speaks {
                self.mouth.say(&self.unspoken[..end], &self.wake);
            }
            self.unspoken.drain(..end);
            self.has_spoken = !all;
        }
    }

    /// More of an answer, from whichever model.
    fn go_on(&mut self, text: &str) {
        // What a voice would read out as "asterisk" is no part of a sentence.
        let text = text.replace(['*', '`', '#', '_'], "");
        self.phase.clear();
        self.log.go_on(&text);
        self.unspoken.push_str(&text);
        self.speak(false);
    }

    fn hear_model(&mut self, event: ChatEvent, now: &Now) {
        self.ever_replied |= matches!(event, ChatEvent::Delta(_) | ChatEvent::ToolCall { .. } | ChatEvent::TurnDone { .. });
        match event {
            ChatEvent::Loading { phase, .. } | ChatEvent::Working(phase) => self.phase = phase,
            ChatEvent::Ready { .. } => self.phase.clear(),
            ChatEvent::Delta(text) => self.go_on(&text),
            ChatEvent::ToolCall { name, args } => {
                let words: Vec<_> = args.iter().map(|(key, value)| format!("{key} {}", brief(value))).collect();
                self.log.add(Who::Tool, format!("{name} {}", words.join(", ")));
                self.carry_out(&name, &args, now);
            }
            ChatEvent::TurnDone { tool_calls, .. } => {
                self.speak(true);
                self.phase.clear();
                self.turn = if tool_calls > 0 { Turn::Acts } else { Turn::None };
            }
            ChatEvent::Failed(why) => self.fail(why),
            ChatEvent::ContextFull => {
                self.fail("The conversation is full; the next question starts a new one.".into());
                (self.chat, self.ever_replied) = (None, false);
            }
        }
    }

    /// The robot's microphones hear what the duck says, also where only this computer says it. Call it in each frame
    /// before they are listened to. `robot_speaks`: the robot itself is still saying something. All that is lined up is
    /// covered to its end at once: it sounds on while the screen stands still.
    pub fn cover_own_voice(&mut self, robot_speaks: bool, voice: Option<&Voice>) {
        let left = voice.map_or(Duration::ZERO, |voice| self.mouth.left(voice));
        // What was called off is not waited for.
        self.ears.undeafen_robot(left + voice::ROBOT_QUACKS);
        if self.mouth.take_began() || robot_speaks || !self.mouth.for_robot.is_empty() || !left.is_zero() {
            self.ears.deafen_robot(left + voice::ROBOT_LATE);
        }
    }

    /// Gives a call to whoever can do it.
    fn carry_out(&mut self, name: &str, args: &[(String, String)], now: &Now) {
        if name == frontier::TOOL {
            let question = args.iter().find(|(key, _)| key == "question").map_or("", |(_, text)| text.trim());
            let number = self.runner.elsewhere();
            if self.asks == Asks::LocalOnly || question.is_empty() {
                return self.runner.answer(number, tools::failed(name, "there is no big brain to ask now; answer in your own words"));
            }
            // The rest of this turn is the big brain's. It is not cut off yet: an emergency stop may be in it.
            self.trails = true;
            let walked = self.runner.clear() | (self.room.as_ref().is_some_and(Room::is_for_model) && self.halt_room(""));
            self.stand_after(walked);
            return self.ponder(question.into());
        }
        // What the packet says of can_walk holds for its reader.
        if !self.may_walk && (room::FOR_PLANNERS.contains(&name) || tools::WALKS.contains(&name) && !self.is_local_fast()) {
            let number = self.runner.elsewhere();
            return self.runner.answer(number, tools::failed(name, NO_WALK));
        }
        if Room::is_tool(name) {
            let number = self.runner.elsewhere();
            let reply = match &mut self.room {
                Some(room) => room.call(number, name, args, now, &mut self.acts),
                None => Some(tools::failed(name, "there is no map of the room")),
            };
            match reply {
                Some(reply) => self.runner.answer(number, reply),
                // One thing at a time moves the legs.
                None => {
                    let walked = self.companion.stop();
                    self.stand_after(walked);
                }
            }
            return;
        }
        if let Some(reply) = self.home.as_mut().and_then(|home| home.call(name, args)) {
            let number = self.runner.elsewhere();
            return self.runner.answer(number, reply);
        }
        self.runner.call(name, args, now, &mut self.acts);
    }

    fn run_omni_tool(&mut self, owner: omni::ToolOwner, name: &str, args: &[(String, String)], now: &Now) {
        let direct = matches!(owner, omni::ToolOwner::Voice(_));
        if !direct && !self.turn.is_none() {
            return self.omni.tool_finished(&owner, tools::failed(name, "the typed conversation is using the planner"));
        }
        // Both models use the same permission checks and hands. A voice command can run beside a projection.
        if direct {
            std::mem::swap(&mut self.runner, &mut self.side);
        }
        self.carry_out(name, args, now);
        let number = self.runner.newest();
        if direct {
            std::mem::swap(&mut self.runner, &mut self.side);
        }
        if let Some(number) = number {
            self.omni_tools.push((number, owner));
        }
    }

    fn finish_omni_tools(&mut self) {
        if self.omni_tools.is_empty() {
            return;
        }
        self.omni_tools.retain(|(number, owner)| {
            let runner = match owner {
                omni::ToolOwner::Voice(_) => &mut self.side,
                omni::ToolOwner::Deep { .. } => &mut self.runner,
            };
            let Some(reply) = runner.take_reply(*number) else { return true };
            self.omni.tool_finished(owner, reply);
            false
        });
        if !self.omni_tools.iter().any(|(_, owner)| matches!(owner, omni::ToolOwner::Voice(_))) {
            self.side.rest();
        }
        if self.turn.is_none() && !self.omni_tools.iter().any(|(_, owner)| matches!(owner, omni::ToolOwner::Deep { .. })) {
            self.runner.rest();
        }
    }

    fn cancel_omni_deep_tools(&mut self) {
        let before = self.omni_tools.len();
        self.omni_tools.retain(|(_, owner)| matches!(owner, omni::ToolOwner::Voice(_)));
        if self.omni_tools.len() != before {
            let walked = self.room.as_ref().is_some_and(Room::is_for_model) && self.halt_room("");
            let walked = self.runner.clear() | walked;
            self.stand_after(walked);
        }
    }

    fn fail(&mut self, why: String) {
        if self.runner.clear() {
            // The stick is let go by the duck's own deadman, but this is sooner.
            self.acts.push(tools::stand_still());
        }
        self.log.add(Who::Note, why);
        // One that never answered is not asked again. One that did keeps its conversation.
        if !self.ever_replied && self.chat.take_if(|chat| chat.is_replaceable()).is_some() {
            self.skip_preferred = true;
        }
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
        self.talk.at = now.at;
        self.talk.drop_late_stranger();
        self.look_at_room(now);
        self.heed_mind(now, voice);
        let duplex = self.omni_active();
        if duplex && self.tick_omni(now, voice) {
            return;
        }
        let events = self.chat.as_ref().map(|chat| chat.poll()).unwrap_or_default();
        // A stop among the calls comes before all of them, wherever it is, and nothing after it.
        if events.iter().any(|event| matches!(event, ChatEvent::ToolCall { name, .. } if name == tools::EMERGENCY_STOP)) {
            self.log.add(Who::Tool, tools::EMERGENCY_STOP);
            self.end_trail();
            self.acts.clear();
            return self.acts.push(Act::EmergencyStop);
        }
        for event in events {
            if !self.trails {
                self.hear_model(event, now);
            } else if matches!(event, ChatEvent::TurnDone { .. } | ChatEvent::Failed(_) | ChatEvent::ContextFull) {
                self.end_trail();
                break;
            }
        }
        self.go_ahead();
        self.hear_big();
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
        // While it says that it comes, it can already be told not to.
        let may_interrupt = self.companion.engine.playing().is_some() || self.runner.walks() || self.room.as_ref().is_some_and(Room::is_busy);
        if !duplex {
            for Utterance { text, clip } in self.ears.tick(self.mouth.is_speaking(voice), may_interrupt) {
                let must_stand = self.hear(&text, clip, voice);
                self.stand_after(must_stand);
            }
        }
        self.talk_on(now, voice);
        // Whether a game goes on is seen before the model hears of it.
        let was_refused = self.is_game_refused();
        self.companion.check(now, &mut self.acts);
        self.note_refusal(was_refused);
        let mute = if self.speaks { self.mouth.failed.as_deref() } else { Some("the operator has muted you") };
        let before = self.acts.len();
        (self.runner.trackers, self.runner.playing) = (self.companion.trackers, self.companion.engine.playing());
        self.runner.trackers.ball |= now.duck.source == DuckSource::Sim;
        self.runner.trackers.person |= now.duck.source == DuckSource::Sim && self.viewer.is_some();
        self.runner.ended = self.companion.ended;
        let docked = self.companion.is_docked();
        self.runner.tick(&Now { mute, docked, ..*now }, &mut self.acts);
        if duplex {
            (self.side.trackers, self.side.playing, self.side.ended) = (self.runner.trackers, self.runner.playing, self.runner.ended);
        }
        self.side.tick(&Now { mute, docked, ..*now }, &mut self.acts);
        if duplex && self.side.asked.is_some() {
            self.runner.asked = self.side.asked.take();
        }
        self.acts[before..].iter().for_each(|act| self.companion.heed(act, now.duck.is_stock_body));
        match self.runner.asked.take() {
            Some(Some(play)) => {
                let walked = self.halt_room("a game began");
                self.stand_after(walked);
                self.companion.begin(play);
            }
            Some(None) if self.stop_moving() | self.companion.end_animate() => self.acts.push(tools::stand_still()),
            _ => {}
        }
        self.live(now, voice);
        self.direct(now, voice);
        for number in self.room.as_mut().map(Room::take_displaced).unwrap_or_default() {
            self.runner.answer(number, tools::failed("walk", "it was sent elsewhere"));
        }
        self.settle_orders(now.at);
        self.finish_omni_tools();
        if matches!(self.turn, Turn::Acts) {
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

    fn is_game_refused(&self) -> bool {
        matches!(self.companion.ended, Some((_, Outcome::Refused)))
    }

    /// Says that the robot has refused the game, if it had not before.
    fn note_refusal(&mut self, was_refused: bool) {
        if let Some((play, how @ Outcome::Refused)) = self.companion.ended.filter(|_| !was_refused) {
            self.log.add(Who::Note, format!("The game \"{}\" is over: {}.", play.name(), how.words()));
        }
    }

    /// What the duck does by itself in this frame.
    fn live(&mut self, now: &Now, voice: &Voice) {
        // Where an agent has turned its head it looks, whoever talks.
        let attends = self.is_addressed() && !self.mind.borrow().pins_gaze(now.at);
        let around = Around {
            listening: attends && self.ears.hears(),
            thinking: !self.turn.is_none() || attends && self.ears.awaits(),
            speech: self.mouth.is_speaking(voice).then(|| self.mouth.beak(voice)),
            ponders: matches!(self.turn, Turn::Ponders { .. }),
            shown: matches!(self.turn, Turn::Sees { .. }) || self.runner.looks(),
            loudness: self.ears.loudness(),
            is_walked: self.runner.walks() || self.room.as_ref().is_some_and(Room::is_busy),
            settles: self.runner.settles(now.at),
        };
        let was_refused = self.is_game_refused();
        self.companion.lamp_is_taken = self.mind.borrow().is_agent();
        let cue = self.companion.tick(now, &around, &mut self.acts);
        self.note_refusal(was_refused);
        let Some(cue) = cue else { return };
        let (words, call) = cue.words();
        if now.duck.source == DuckSource::Sim {
            self.acts.push(Act::Call(call));
        } else if matches!(cue, Cue::Greets | Cue::Goal | Cue::PickedUp | Cue::Recovered | Cue::Quacks) {
            // The robot has one sound of its own, and it is loud.
            self.acts.push(Act::Send(UiCmd::Quack));
        }
        // It has just said so in other words.
        let is_said = matches!(cue, Cue::Coming | Cue::Follows | Cue::SeesBall | Cue::Dances) && now.at < self.talk.said_play_until;
        if self.speaks && !words.is_empty() && !is_said && !self.omni_active() {
            self.acts.push(Act::Say(words.into()));
        }
    }

    /// Lets the local model choose what a duck does next that is let loose, now and then and without waiting for it.
    fn direct(&mut self, now: &Now, voice: &Voice) {
        if let Some(why) = self.companion.gave_up.take() {
            self.log.add(Who::Note, why);
            self.notice = Some(why.into());
        }
        if !self.companion.is_animated() {
            return self.director.end();
        }
        let is_needed = !self.turn.is_none() || self.ears.hears() || self.ears.awaits() || self.companion.engine.playing().is_some();
        if is_needed || now.stopped || now.paused || now.hands || self.mind.borrow().is_agent() || self.omni_active() {
            // A picture that is under way by now may be the operator's.
            return self.director.rest(now.at);
        }
        if let Some((idea, line)) = self.director.poll(now.at) {
            self.log.add(Who::Tool, format!("animate: {} {line}", idea.name()));
            self.companion.engine.animated_mut().into_iter().for_each(|animate| animate.suggest(idea));
            if self.speaks && !line.is_empty() {
                self.acts.push(Act::Say(line));
            }
        }
        if self.director.is_blind(now.at) {
            (self.capture, self.encoding) = (None, None);
            self.ask_director(None);
        }
        let large = self.mind.borrow().mode() == MindMode::LocalDeep26B;
        if !self.mouth.is_speaking(voice) && self.director.is_due(now.at, large) {
            if self.sees {
                self.director.wait_for_picture(now.at);
                self.acts.push(Act::Look);
            } else {
                self.ask_director(None);
            }
        }
    }

    fn ask_director(&mut self, image: Option<ToolImage>) {
        let (at, large) = (self.talk.at, self.mind.borrow().mode() == MindMode::LocalDeep26B);
        let around = self.room.as_ref().zip(self.shown.as_ref()).and_then(|(room, duck)| Some((room.summary(duck, at)?, room.world().frontiers.targets.iter().flatten().count())));
        let (around, frontiers) = around.unwrap_or_else(|| ("nothing is known of it yet".into(), 0));
        let question = format!(
            "{} Legs: {}. Somebody near: {}. Ball seen: {}. Unexplored places: {frontiers}. He has just done: {}. The room: {around}. What next?",
            if image.is_some() { "The picture is what his eye sees now." } else { "There is no picture now." },
            if self.companion.may_roam() { "free" } else { "must rest, so only look or greet" },
            self.companion.person.is_some(), self.companion.ball.is_some(), self.companion.engine.animated().map_or("look", |animate| animate.last().name()),
        );
        if self.director.chat.is_none() {
            self.director.chat = Some(start_chat(&self.wake, self.director.skip_preferred, Part::Directs { large }));
        }
        self.director.ask(at, question, image);
    }

    /// Where the model runs, or what is being done to reach it.
    pub fn status(&self, out: &mut String) {
        if let Some(left) = self.mind.borrow().lease_left(self.talk.at) {
            return out.push_str(&format!("An agent from outside, for another {left:.0} s"));
        }
        if self.omni_active() && self.turn.is_none() {
            return out.push_str("Local Omni Voice");
        }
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
            _ if !self.omni.ready && self.omni_active() => "Loading Omni Voice…",
            _ if self.omni.deep_active() => "Asking the deep brain…",
            (Turn::None, Mic::Open) if self.omni_active() => "Listening",
            _ if !self.ears.partial.is_empty() => &self.ears.partial,
            _ if self.ears.awaits() => "Understanding…",
            _ if self.ears.lacks_sound() => "Elvis's microphone sends no sound",
            (_, Mic::Held) => "Listening: let go when you are done",
            (Turn::Sees { .. }, _) => "Looking…",
            (Turn::Thinks | Turn::Waits { .. }, _) => "Thinking…",
            (Turn::Ponders { .. }, _) => "Asking the big brain…",
            (Turn::Acts, _) => "Acting…",
            (Turn::None, Mic::Open) if self.talk.awaits_name() => "Listening for your name",
            (Turn::None, Mic::Open) if self.talk.is_awake() => "Listening",
            (Turn::None, Mic::Open) => "Say \"Hey Elvis\"",
            (Turn::None, Mic::Off) => self.ears.trouble.as_deref().or(self.mouth.failed.as_deref()).unwrap_or("Hold Space to talk to Elvis, or type"),
        }
    }

    /// What the duck says to `question`, as far as it got. `None` once something else was asked.
    pub fn answer_to(&self, question: &str) -> Option<&str> {
        let asked = self.log.lines.iter().rposition(|(who, _)| *who == Who::Operator)?;
        let says = self.log.lines[asked + 1..].iter().rfind(|(who, _)| *who == Who::Duck);
        (self.log.lines[asked].1.trim() == question).then(|| says.map_or("", |(_, text)| text.trim()))
    }

    /// Writes the conversation if it changed since the last time, and tells whether it did.
    pub fn take_log(&mut self, out: &mut String) -> bool {
        if !std::mem::take(&mut self.log.changed) {
            return false;
        }
        for (who, text) in &self.log.lines {
            out.push_str(match who {
                Who::Operator => "You:  ",
                Who::Duck => "Elvis:  ",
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
mod mind_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::SPEECH_RATE;
    use crate::test_alloc::measured;
    use crate::types::Motion;
    use fab_microduck::behavior::DuckMode;
    use voice::QuickReply;
    use wake::{halt, Halt};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Debug, PartialEq)]
    pub(in crate::ai) enum Told {
        Ask(String),
        Answer(Vec<bool>),
        Picture,
        Stop,
    }

    #[derive(Clone, Default)]
    pub(in crate::ai) struct Script(Rc<RefCell<(Vec<ChatEvent>, Vec<Told>)>>, bool);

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
        fn is_replaceable(&self) -> bool {
            self.1
        }
    }

    impl Script {
        pub(in crate::ai) fn says(&self, events: impl IntoIterator<Item = ChatEvent>) {
            self.0.borrow_mut().0.extend(events);
        }
        pub(in crate::ai) fn told(&self) -> Vec<Told> {
            std::mem::take(&mut self.0.borrow_mut().1)
        }
    }

    pub(in crate::ai) fn call(name: &str, args: &[(&str, &str)]) -> ChatEvent {
        ChatEvent::ToolCall { name: name.into(), args: args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect() }
    }

    pub(in crate::ai) fn done(tool_calls: usize) -> ChatEvent {
        ChatEvent::TurnDone { tool_calls, tokens: 0, secs: 0., context_used: 0, context_max: 0 }
    }

    /// A brain that does not speak: no engine is looked for.
    pub(in crate::ai) fn brain() -> (Brain, Script, DuckSnapshot, Voice) {
        let script = Script::default();
        let brain = Brain { chat: Some(Box::new(script.clone())), speaks: false, ..Brain::default() };
        let mut duck = DuckSnapshot::new(DuckSource::Sim);
        (duck.mode, duck.connected) = (DuckMode::Stand, true);
        (brain, script, duck, Voice::new().0)
    }

    pub(in crate::ai) fn now(at: f64, duck: &DuckSnapshot) -> Now<'_> {
        Now { at, duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false }
    }

    #[test]
    fn a_question_leads_through_tools_to_an_answer() {
        let (mut brain, script, duck, mut voice) = brain();
        assert!(!brain.ask("  ", false, None) && !brain.is_busy());
        brain.ask("Show me how you walk", false, None);
        script.says([ChatEvent::Delta("On my ".into()), ChatEvent::Delta("way. ".into()), call("walk", &[("vx", "0.1"), ("duration_s", "1")]), call("walk", &[("vx", "NaN"), ("duration_s", "1")]), done(2)]);
        for frame in 0..80 {
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
        }
        assert_eq!(script.told(), [Told::Ask("Show me how you walk".into()), Told::Answer(vec![false, true])]);
        let last = brain.acts.iter().rev().find_map(|act| if let Act::Send(UiCmd::Drive(stick)) = act { Some(stick.speeds) } else { None });
        assert_eq!(last, Some([0.; 3]));
        assert!(brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::Head(_))))), "it lives meanwhile");
        script.says([ChatEvent::Delta("Here I am".into()), done(0)]);
        brain.tick(&now(2., &duck), &mut voice);
        assert!(!brain.is_busy());
        let mut log = String::new();
        assert!(brain.take_log(&mut log));
        assert!(log.starts_with("You:  Show me how you walk\n\nElvis:  On my way.\n\n") && log.ends_with("Elvis:  Here I am\n\n"), "{log}");
        assert!(!brain.take_log(&mut log));
        brain.acts.clear();
        assert_eq!(measured(|| brain.tick(&now(3., &duck), &mut voice)), 0, "a resting brain costs nothing");
    }

    #[test]
    fn the_model_has_ideas_for_a_loose_duck_that_does_not_wait_for_them() {
        use crate::companion::animate::Idea;
        use crate::companion::host::Idle;
        let read = director::read;
        assert_eq!(read("Sure!\n```json\n{\"do\": \"Pick\", \"say\": \"*Ooh*, a crumb!\"}\n```"), Some((Idea::Pick, "Ooh, a crumb!".into())));
        assert_eq!(read("{\"do\":\"wander\"}"), Some((Idea::Wander, String::new())));
        assert_eq!(read(&format!("{{\"do\":\"sit\",\"say\":\"{}\"}}", "quack ".repeat(40))), Some((Idea::Sit, String::new())));
        for nothing in ["", "I would kick it", "{\"do\":\"explode\"}", "{\"do\":", "}{", "{\"do\":3}"] {
            assert_eq!(read(nothing), None, "{nothing}");
        }

        let (mut brain, _, mut duck, mut voice) = brain();
        duck.policy.loaded = 1;
        brain.companion.idle = Idle::Full;
        let director = Script::default();
        brain.companion.animate(&now(0., &duck)).unwrap();
        let mut run = |brain: &mut Brain, from: u32, to: u32, answer: Option<&str>| {
            let (mut asks, mut chosen, mut acts) = (0, false, 0);
            for frame in from * 60..to * 60 {
                if brain.director.chat.is_none() {
                    brain.director.chat = Some(Box::new(director.clone()));
                }
                brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
                for told in director.told() {
                    if let Told::Ask(text) = told {
                        asks += 1;
                        assert!(text.contains("There is no picture now.") && text.contains("Legs: free"), "{text}");
                        director.says(answer.map(|text| ChatEvent::Delta(text.into())).into_iter().chain([if answer.is_some() { done(0) } else { ChatEvent::Failed("gone".into()) }]));
                    }
                }
                chosen |= brain.companion.engine.animated().is_some_and(|animate| animate.chosen() == Some(Idea::Greet));
                acts += brain.acts.drain(..).count();
            }
            (asks, chosen, acts)
        };
        let (asks, chosen, _) = run(&mut brain, 0, 60, Some("{\"do\":\"greet\",\"say\":\"\"}"));
        assert!((2..=5).contains(&asks) && chosen, "{asks} {chosen}");
        // Without a model it lives on, and that one is left alone for a while.
        let (asks, _, acts) = run(&mut brain, 60, 120, None);
        assert!((1..=2).contains(&asks) && acts > 100, "{asks} {acts}");
        brain.cancel(None);
        assert!(!brain.companion.is_animated());
        assert_eq!(run(&mut brain, 120, 160, None).0, 0);
    }

    #[test]
    fn the_operators_question_gets_its_picture_though_the_loose_duck_wanted_one() {
        let (mut brain, script, duck, mut voice) = brain();
        brain.companion.animate(&now(0., &duck)).unwrap();
        let mut frame = 0;
        while !brain.acts.contains(&Act::Look) {
            assert!(frame < 1200, "it never looks");
            brain.acts.clear();
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
            frame += 1;
        }
        let own = brain.begin_capture();
        assert!(brain.director.sees() && brain.wants_picture() == Some(own));
        brain.acts.clear();
        brain.ask("What is this?", true, None);
        let asked = brain.begin_capture();
        brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
        assert!(!brain.director.sees() && brain.wants_picture() == Some(asked));
        brain.see(own, Err("late".into()));
        assert!(script.told().is_empty() && brain.wants_picture() == Some(asked));
    }

    #[test]
    fn an_emergency_stop_ends_the_turn_the_walk_and_the_speech() {
        for by_button in [true, false] {
            let (mut brain, script, duck, mut voice) = brain();
            brain.ask("Surprise me", false, None);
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
    fn once_the_operator_relaxed_the_duck_no_call_of_that_turn_gets_it_up() {
        let (mut brain, script, mut duck, mut voice) = brain();
        (duck.source, duck.session) = (DuckSource::LiveLink, 1);
        brain.follow(&duck, None);
        let rise = || call("run_skill", &[("skill", "stand_up")]);
        let rises = |brain: &Brain| brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::Skill(_) | Motion::Enable))));
        brain.ask("Look, then get up", false, None);
        script.says([call("look_camera", &[]), rise(), done(2)]);
        brain.tick(&now(0., &duck), &mut voice);
        // Relax is pressed while the picture is on its way; the robot tells of it only later.
        brain.yield_walk(0.1);
        for frame in 1..300 {
            if frame == 30 {
                duck.mode = DuckMode::Limp;
            }
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
        }
        assert_eq!(script.told(), [Told::Ask("Look, then get up".into()), Told::Answer(vec![true, true])]);
        // Nor does one that the model asks for afterwards.
        script.says([rise(), done(1)]);
        (300..360).for_each(|frame| brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice));
        assert_eq!(script.told(), [Told::Answer(vec![true])]);
        assert!(!rises(&brain), "{:?}", brain.acts);
        // The operator asks for it.
        brain.ask("Get up", false, None);
        script.says([rise(), done(1)]);
        brain.tick(&now(6., &duck), &mut voice);
        assert!(rises(&brain));
    }

    #[test]
    fn a_game_that_cannot_begin_is_not_told_as_started() {
        // The last one arrives in the very frame that would tell of the start.
        for refused_at in [Some(3), Some(36), None] {
            let refuses = refused_at.is_some();
            let (mut brain, script, mut duck, mut voice) = brain();
            (duck.source, duck.session) = (DuckSource::LiveLink, 1);
            brain.follow(&duck, None);
            brain.ask("Surprise me", false, None);
            script.told();
            script.says([call("dance_party", &[]), done(1)]);
            for frame in 0..60 {
                if refused_at == Some(frame) {
                    assert_eq!(script.told(), [], "nothing is told yet");
                    duck.notice = crate::types::Notice::Refused(crate::link::kind::HEAD);
                }
                brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
            }
            let mut log = String::new();
            brain.take_log(&mut log);
            assert_eq!(log.matches("is over").count(), usize::from(refuses), "{log}");
            assert_eq!((script.told(), brain.companion.engine.playing().is_some()), (vec![Told::Answer(vec![refuses])], !refuses));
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
    fn a_stop_behind_a_question_for_the_big_brain_is_not_lost() {
        let ask = || call(frontier::TOOL, &[("question", "Why is the sky blue?")]);
        for comes_later in [false, true] {
            let (mut brain, script, duck, mut voice) = brain();
            let big = Script::default();
            let asked = big.clone();
            brain.start_big = Box::new(move |_, _| Box::new(asked.clone()));
            brain.ask("Careful!", false, None);
            if comes_later {
                script.says([ask()]);
                brain.tick(&now(0., &duck), &mut voice);
                assert_eq!(big.told().len(), 1);
                // Whatever else the model still wants is not done.
                script.says([call("walk", &[("vx", "0.2"), ("duration_s", "1")])]);
                brain.tick(&now(0.02, &duck), &mut voice);
                assert!(!brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(_)))), "{:?}", brain.acts);
                script.says([call("emergency_stop", &[]), done(3)]);
            } else {
                script.says([ask(), call("emergency_stop", &[]), done(2)]);
            }
            brain.tick(&now(0.04, &duck), &mut voice);
            assert_eq!(brain.acts, [Act::EmergencyStop]);
            assert!(big.told().is_empty());
        }
    }

    /// The model hands a question on and has not ended that turn; the big brain has then ended so.
    fn handed_on(ends: [ChatEvent; 2]) -> (Brain, Script, DuckSnapshot, Voice) {
        let (mut brain, script, duck, mut voice) = brain();
        let big = Script::default();
        let asked = big.clone();
        brain.start_big = Box::new(move |_, _| Box::new(asked.clone()));
        brain.ask("Careful!", false, None);
        script.says([call(frontier::TOOL, &[("question", "Why is the sky blue?")])]);
        brain.tick(&now(0., &duck), &mut voice);
        assert!(brain.trails && big.told().len() == 1 && script.told().len() == 1);
        big.says(ends);
        brain.tick(&now(0.1, &duck), &mut voice);
        assert!(brain.trails && brain.big.is_none());
        brain.acts.clear();
        (brain, script, duck, voice)
    }

    fn walk() -> ChatEvent {
        call("walk", &[("vx", "0.2"), ("duration_s", "1")])
    }

    fn is_walk(act: &Act) -> bool {
        matches!(act, Act::Send(command) if matches!(command.unscoped(), UiCmd::Drive(stick) if stick.speeds != [0.; 3]))
    }

    #[test]
    fn a_late_stop_is_obeyed_though_the_big_brain_has_failed_early() {
        let (mut brain, script, duck, mut voice) = handed_on([ChatEvent::Failed("nobody is logged in".into()), done(0)]);
        // The question is the local model's again, which is asked only when it has ended the old turn.
        assert!(script.told().is_empty() && brain.is_busy());
        script.says([walk(), ChatEvent::Delta("Hm.".into())]);
        brain.tick(&now(0.2, &duck), &mut voice);
        assert!(!brain.acts.iter().any(is_walk) && brain.unspoken.is_empty() && script.told().is_empty());
        script.says([walk(), call("emergency_stop", &[]), done(3)]);
        brain.tick(&now(0.3, &duck), &mut voice);
        assert_eq!(brain.acts, [Act::EmergencyStop]);

        // Without a stop in it the question follows its end, and is answered as ever.
        let (mut brain, script, duck, mut voice) = handed_on([ChatEvent::Failed("nobody is logged in".into()), done(0)]);
        script.says([walk(), done(2)]);
        brain.tick(&now(0.2, &duck), &mut voice);
        assert_eq!(script.told(), [Told::Stop, Told::Ask("Why is the sky blue?".into())]);
        script.says([walk(), done(1)]);
        brain.tick(&now(0.3, &duck), &mut voice);
        brain.tick(&now(0.4, &duck), &mut voice);
        assert!(brain.acts.iter().any(is_walk), "{:?}", brain.acts);
    }

    #[test]
    fn a_late_stop_is_obeyed_though_the_big_brain_has_answered_early() {
        let answers = || [ChatEvent::Delta("Blue light bounces.".into()), done(0)];
        let (mut brain, script, duck, mut voice) = handed_on(answers());
        assert!(!brain.is_busy());
        script.says([walk(), call("run_skill", &[("skill", "kick_left")])]);
        for at in [0.2, 0.3] {
            brain.tick(&now(at, &duck), &mut voice);
            assert!(!brain.acts.iter().any(|act| is_walk(act) || matches!(act, Act::Send(command) if matches!(command.unscoped(), UiCmd::Skill(_)))), "{:?}", brain.acts);
        }
        // Nor does the next question hide it, or let what it still wants pass for its answer.
        brain.ask("And the sea?", false, None);
        script.says([walk()]);
        brain.tick(&now(0.4, &duck), &mut voice);
        assert!(!brain.acts.iter().any(is_walk) && script.told().is_empty() && brain.is_busy());
        script.says([call("emergency_stop", &[]), done(4)]);
        brain.tick(&now(0.5, &duck), &mut voice);
        assert_eq!(brain.acts, [Act::EmergencyStop]);

        // However long the old turn takes, the next question waits for its end and does not cut it off.
        for stops in [true, false] {
            let (mut brain, script, duck, mut voice) = handed_on(answers());
            brain.ask("And the sea?", false, None);
            for later in 1..=8 {
                brain.tick(&now(f64::from(later) * frontier::PATIENCE, &duck), &mut voice);
                assert!(brain.trails && brain.is_busy() && script.told().is_empty(), "{later}");
            }
            brain.acts.clear();
            let at = 9. * frontier::PATIENCE;
            if stops {
                script.says([walk(), call("emergency_stop", &[])]);
                brain.tick(&now(at, &duck), &mut voice);
                assert_eq!(brain.acts, [Act::EmergencyStop]);
            } else {
                script.says([walk(), done(2)]);
                brain.tick(&now(at, &duck), &mut voice);
                assert!(matches!(&script.told()[..], [Told::Stop, Told::Ask(text)] if text.starts_with("And the sea?")));
            }
        }
        // The operator can end it.
        let (mut brain, script, _, mut voice) = handed_on(answers());
        brain.ask("And the sea?", false, None);
        brain.cancel(Some(&mut voice));
        assert!(script.told().contains(&Told::Stop) && !brain.trails && !brain.is_busy());
    }

    #[test]
    fn a_picture_that_waits_is_not_shown_once_the_operator_has_switched_the_vision_off() {
        let image = || ToolImage { label: "duck eye".into(), png: Arc::from([0u8; 4]) };
        // Seen all the time; switched off, by the app or behind its back; and on again before its turn came.
        let switches: [(fn(&mut Brain), bool); 4] = [(|_| {}, true), (|brain| brain.let_see(false), false), (|brain| brain.sees = false, false), (|brain| { brain.let_see(false); brain.let_see(true) }, false)];
        for (switch, is_shown) in switches {
            let (mut brain, script, duck, mut voice) = handed_on([ChatEvent::Delta("Blue light bounces.".into()), done(0)]);
            brain.ask("What is this?", true, None);
            let id = brain.begin_capture();
            brain.see(id, Ok(image()));
            assert!(matches!(brain.turn, Turn::Waits { image: Some(_), .. }) && script.told().is_empty());
            switch(&mut brain);
            script.says([done(1)]);
            brain.tick(&now(0.2, &duck), &mut voice);
            let told = script.told();
            assert_eq!(told.contains(&Told::Picture), is_shown, "{told:?}");
            assert!(matches!(told.last(), Some(Told::Ask(text)) if text.starts_with("What is this?")));
        }
        // One that is still being taken is not waited for.
        let (mut brain, script, ..) = brain();
        brain.ask("What is this?", true, None);
        let id = brain.begin_capture();
        brain.let_see(false);
        assert_eq!(script.told(), [Told::Ask("What is this?".into())]);
        brain.let_see(true);
        brain.see(id, Ok(image()));
        assert!(script.told().is_empty());
        // Nor is one kept for a model that is still being chosen.
        let chat = Choosing { coming: channel().1, state: RefCell::default(), is_over: Arc::default() };
        chat.state.borrow_mut().waiting = vec![Input::Picture(image()), Input::Ask("What is this?".into())];
        chat.forget_pictures();
        assert!(matches!(chat.state.borrow().waiting[..], [Input::Ask(_)]));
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
    fn a_game_outlives_the_turn_but_neither_a_stop_nor_another_duck() {
        let plays = |brain: &Brain| brain.companion.engine.playing();
        for ends in 0..6 {
            let (mut brain, script, duck, mut voice) = brain();
            let other = DuckSnapshot { source: DuckSource::LiveLink, session: 1, ..duck };
            brain.ask("What shall we play", false, None);
            script.says([call("kick_ball", &[]), done(1)]);
            for frame in 0..30 {
                brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
            }
            assert_eq!(plays(&brain), Some(Play::KickBall));
            // Also between turns the game can be interrupted.
            let turn = std::mem::take(&mut brain.turn);
            assert!(brain.is_busy());
            brain.turn = turn;
            assert_eq!(script.told(), [Told::Ask("What shall we play".into())], "its end is not known yet");
            // Something else is said meanwhile.
            brain.ask("You are funny", false, None);
            brain.tick(&now(0.6, &duck), &mut voice);
            assert_eq!(plays(&brain), Some(Play::KickBall));
            let mut now = now(0.7, &duck);
            match ends {
                0 => _ = brain.ask("Stop, please!", false, None),
                1 => _ = brain.cancel(None),
                2 => brain.yield_walk(0.7),
                3 => script.says([call("stop_playing", &[]), done(1)]),
                4 => now.stopped = true,
                _ => {
                    brain.follow(&other, None);
                    now.duck = &other;
                }
            }
            brain.tick(&now, &mut voice);
            assert_eq!(plays(&brain), None, "{ends}");
        }
    }

    #[test]
    fn a_bare_stop_is_obeyed_here_and_no_model_hears_it() {
        for text in [
            "stop", "STOP!", "Duck, stop!", "duck stop", "Hey duck, stop!", "halt", "Freeze!", "  wait, wait", "Please stop now.", "Can you stop, please?", "Stop walking!",
            // Two utterances in one breath, whichever came first.
            "Let us dance. Duck, stop!", "Come over here\nstop", "Stop!\nWhat is this?",
        ] {
            let (mut brain, script, duck, mut voice) = brain();
            brain.speaks = true;
            brain.companion.begin(Play::Dance);
            assert!(brain.ask(text, true, None), "the duck is told to stand still: {text}");
            assert_eq!((brain.companion.engine.playing(), &brain.acts[..]), (None, &[Act::Quick(QuickReply::Stop)][..]), "{text}");
            brain.acts.clear();
            brain.speaks = false;
            (0..60).for_each(|frame| brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice));
            assert!(script.told().is_empty() && !brain.is_busy());
            assert!(!brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(_) | UiCmd::Scoped(_, Motion::Skill(_))))), "{:?}", brain.acts);
        }
        for text in ["Stop, I want to show you something", "Wait for me!"] {
            assert_eq!(halt(text), Halt::AndMore, "{text}");
        }
        for text in ["", "don't stop", "Please don’t stop dancing", "Never stop!", "Stopwatch", "Where is the bus stop?", "What does freeze mean?"] {
            assert_eq!(halt(text), Halt::No, "{text}");
        }
    }

    #[test]
    fn a_model_that_never_answered_is_not_asked_again() {
        for replied in [false, true] {
            let (mut brain, _, duck, mut voice) = brain();
            let script = Script(Rc::default(), true);
            brain.chat = Some(Box::new(script.clone()));
            brain.ask("Hello", false, None);
            script.says(replied.then(|| ChatEvent::Delta("Hi".into())).into_iter().chain([ChatEvent::Failed("gone".into())]));
            brain.tick(&now(0., &duck), &mut voice);
            // What was said is kept, else the hub chooses.
            assert_eq!((brain.chat.is_some(), brain.skip_preferred, brain.is_busy()), (replied, !replied, false));
            brain.start_over();
            assert!(brain.chat.is_none() && !brain.skip_preferred && !brain.ever_replied);
        }
        // A search that nobody waits for any more begins no session.
        let is_over = Arc::new(AtomicBool::new(false));
        drop(Choosing { coming: channel().1, state: RefCell::default(), is_over: is_over.clone() });
        assert!(is_over.load(Ordering::Relaxed));
    }

    #[test]
    fn a_game_that_the_robot_refuses_is_told_of_once() {
        let (mut brain, _script, mut duck, mut voice) = brain();
        (duck.source, duck.session, duck.notice) = (DuckSource::LiveLink, 1, crate::types::Notice::Refused(crate::link::kind::HEAD));
        brain.follow(&duck, None);
        brain.companion.begin(Play::FollowMe);
        (0..30).for_each(|frame| brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice));
        let mut log = String::new();
        brain.take_log(&mut log);
        assert_eq!((log.matches("refuses").count(), brain.is_busy()), (1, false), "{log}");
    }

    #[test]
    fn the_duck_turns_to_whoever_talks_before_the_model_has_answered() {
        let (mut brain, _script, duck, mut voice) = brain();
        brain.tick(&now(0., &duck), &mut voice);
        assert!(brain.acts.is_empty(), "nobody has talked to it yet: it is not moved");
        brain.ears.mic = Mic::Held;
        let mut moved = 0f32;
        // Its head is on its way well within 150 ms.
        for frame in 1..=7 {
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
        }
        for act in brain.acts.drain(..) {
            if let Act::Send(UiCmd::Scoped(_, Motion::Head(head))) = act {
                moved = moved.max(head.into_iter().fold(0., |most, v| most.max(v.abs())));
            }
        }
        assert!(moved > 0.05, "{moved}");
        // It chirps once when it begins to think, not at every step of it.
        brain.ears.mic = Mic::Off;
        brain.ask("Hello", false, None);
        for frame in 8..60 {
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
        }
        assert_eq!(brain.acts.iter().filter(|act| matches!(act, Act::Call(_))).count(), 1);
        assert!(!brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(_)))));
    }

    #[test]
    fn the_quickest_model_that_sees_is_taken_if_it_is_there() {
        let choice = |found: &[&str]| best_of(RATHER, found.iter().copied());
        assert_eq!(choice(&["qwen3.5-9b", "claude-cli"]), None, "the hub's own choice");
        assert_eq!(choice(&[]), None);
        assert_eq!(best_of(Part::OmniPlans.rather(), ["gemma-4-26b-a4b-vision", "qwen3.8-27b"]), Some("qwen3.8-27b"));
        assert_eq!(best_of(Part::OmniPlans.rather(), ["qwen3.8-27b", "qwen3.8-27b-vision"]), Some("qwen3.8-27b-vision"));
        assert_eq!(choice(&["qwen3.5-9b", "gemma-4-26b-a4b"]), Some("gemma-4-26b-a4b"));
        assert_eq!(choice(&["gemma-4-26b-a4b-vision", "gemma-4-e4b-vision"]), Some("gemma-4-e4b-vision"));
        assert_eq!(choice(&["gemma-4-26b-a4b", "qwen3.5-9b", "gemma-4-e4b"]), Some("gemma-4-e4b"));
        assert_eq!(REACH, ChatReach::Machine, "what the duck sees and hears stays on this computer");
        assert!(shows_something("Guess what I'm holding!") && shows_something("What is this?") && !shows_something("Come over here"));
        assert!(!PROMPT.to_ascii_lowercase().contains("nfc"));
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
