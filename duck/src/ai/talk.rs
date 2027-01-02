//! Who talks with the duck, and what it does for them before any model has heard a word: it answers to its name,
//! knows people by face and voice, learns names, and begins its games.
//!
//! The quickest way through is a call by its name: [`Brain::hear`] puts the reply into the acts of the same
//! frame, unless a look at who it is may still name them, which it waits [`KNOWS_WITHIN`] for.
use super::frontier::{clean, is_question, Asks, PATIENCE, PROVIDERS};
use super::room::{why_of, Ended};
use super::tools::{Act, Now};
use super::voice::{Clip, Mic, QuickReply};
use super::wake::{halt, understand, Halt, Heard};
use super::{shows_something, Brain, Turn, Who};
use crate::audio::{Call, Voice};
use crate::companion::play_modes::Play;
use crate::companion::Sighting;
use crate::people::{PeopleEvent, Traits};
use crate::types::{DuckSource, UiCmd};
use makepad_ai_hub::local_llm::ChatEvent;
use std::time::Instant;

/// How long somebody may talk on without calling the duck by its name: after it was called, and after it has
/// last spoken, s.
const AFTER_WAKE: f64 = 8.;
const AFTER_SPEECH: f64 = 15.;
/// How long a reply waits for whose face or voice it is, s.
const KNOWS_WITHIN: f64 = 0.35;
/// How long it waits for a name it asked for, and for a face to go with a name, s.
const NAME_WITHIN: f64 = 10.;
const FACE_WITHIN: f64 = 5.;
/// Somebody who did not tell their name is not asked again so soon, s.
const ASKS_AGAIN: f64 = 180.;
/// So long somebody counts as still there, s.
const STAYS: f64 = 90.;
/// How often it looks who is there by itself, and how often it turns to somebody for that, s.
const WATCHES_EVERY: f64 = 1.5;
const GLANCES_EVERY: f64 = 12.;

/// Why a face and a voice were looked up.
enum Why {
    /// The duck was called; the reply waits until then.
    Wake { heard: Option<Instant>, until: f64 },
    /// To know who talks.
    Speaker,
    /// To remember them by that name.
    Learn(String),
    WhoAmI,
}

/// Somebody was asked for their name.
struct Stranger {
    traits: Traits,
    until: f64,
}

/// Somebody who told their name and was not seen.
struct Faceless {
    name: String,
    until: f64,
    /// They were asked to look into the camera.
    asked: bool,
}

#[derive(Default)]
pub struct Talk {
    pub(super) at: f64,
    /// Until then the duck need not be called by its name.
    awake_until: f64,
    /// Somebody has talked to it since it was last left alone.
    is_engaged: bool,
    /// Who talks with it, and when they last did.
    person: Option<(String, f64)>,
    stranger: Option<Stranger>,
    asked_name: Option<f64>,
    lookups: Vec<(u64, Why)>,
    lookup: u64,
    /// The newest lookup when somebody was last forgotten. What it and those before it bring is of nobody.
    forgotten: u64,
    /// A name that still wants a face, until then.
    faceless: Option<Faceless>,
    /// Which picture was last looked at for faces, when, and when the duck last turned to one.
    watched: (u64, f64),
    glanced: f64,
    /// Where it was told to go; done in the next frame, which knows how the duck is.
    pub(super) going: Option<String>,
    pub(super) said_play_until: f64,
    events: Vec<PeopleEvent>,
}

impl Talk {
    pub fn awaits_name(&self) -> bool {
        self.stranger.as_ref().is_some_and(|stranger| self.at < stranger.until)
    }

    /// Sends the duck to the place with that name, in the next frame.
    pub fn go_to(&mut self, place: String) {
        self.going = Some(place);
    }

    pub fn is_awake(&self) -> bool {
        self.at < self.awake_until
    }

    /// Who talks with the duck, if it knows them.
    pub fn person(&self) -> Option<&str> {
        self.person.as_ref().filter(|(_, at)| self.at - at < STAYS).map(|(name, _)| name.as_str())
    }

    /// Forgets the face and the voice of somebody who has not told their name in time. Call it before anything
    /// gives them more time: whoever talks now may be somebody else.
    pub(super) fn drop_late_stranger(&mut self) {
        let at = self.at;
        self.stranger.take_if(|stranger| at >= stranger.until);
    }

    /// Another duck is shown: nobody has talked to that one.
    pub(super) fn part(&mut self) {
        *self = Self { at: self.at, lookup: self.lookup, forgotten: self.forgotten, ..Self::default() };
    }
}

impl Brain {
    /// What a microphone heard. One that is always open hears many things that are not for the duck: those are
    /// neither answered nor written down. Returns whether the duck must be told to stand still.
    pub(super) fn hear(&mut self, text: &str, clip: Clip, voice: &mut Voice) -> bool {
        let (heard, is_named) = understand(text, self.talk.awaits_name());
        // No model is asked first where an agent thinks: whatever begins with a stop is one.
        let is_stop = heard == Heard::Stop || halt(text) != Halt::No && self.mind.borrow().is_agent();
        // It may be the duck's own voice. A stop in it is obeyed all the same.
        if clip.over_speech && !is_stop {
            return false;
        }
        if clip.is_open() {
            // A small model writes this for a breath or a door.
            let is_noise = matches!(text.trim().trim_end_matches(['.', '!', '?']).to_ascii_lowercase().as_str(), "you" | "thank you" | "bye" | "");
            let is_meant = is_named || self.talk.is_awake() || self.talk.awaits_name() && !matches!(heard, Heard::Ask(_));
            let stops = is_stop && (self.is_busy() || self.mouth.is_speaking(voice) || self.mouth.awaits_sound());
            if !stops && (!is_meant || is_noise) {
                return false;
            }
        }
        self.obey(heard, text, shows_something(text) && self.sees, clip, Some(voice))
    }

    /// Does what was understood, or hands it to the model.
    pub(super) fn obey(&mut self, heard: Heard, text: &str, look: bool, clip: Clip, voice: Option<&mut Voice>) -> bool {
        self.talk.drop_late_stranger();
        let halts = heard == Heard::Stop || halt(text) != Halt::No;
        let is_agent = {
            let mut mind = self.mind.borrow_mut();
            mind.hear(text, self.talk.person(), halts, self.talk.at);
            mind.is_agent()
        };
        if is_agent && heard != Heard::Stop {
            if halts {
                // The rest of what was said is the agent's, but to stand still waits for nobody.
                self.end_turn(voice);
                self.stop_moving();
                self.companion.end_animate();
            }
            // It is for the agent to answer and to act.
            self.log.add(Who::Operator, text);
            (self.talk.is_engaged, self.talk.awake_until) = (true, self.talk.at + AFTER_WAKE);
            if !clip.pcm.is_empty() {
                self.look_up(Why::Speaker, clip.pcm);
            }
            return halts;
        }
        let walked = self.end_turn(voice) | (halts && self.stop_moving() | self.companion.end_animate());
        self.log.add(Who::Operator, text);
        (self.talk.is_engaged, self.talk.awake_until) = (true, self.talk.at + AFTER_WAKE);
        let is_answer = matches!(heard, Heard::Name(_));
        if !is_answer && !matches!(heard, Heard::Wake) {
            self.talk.stranger = None;
        }
        // Whoever gives an order need not wait until it is known who they are.
        if !matches!(heard, Heard::Wake | Heard::WhoAmI | Heard::Name(_) | Heard::Stop) && !clip.pcm.is_empty() {
            self.look_up(Why::Speaker, clip.pcm.clone());
        }
        match heard {
            Heard::Stop => {
                self.stop_moving();
                self.quick(QuickReply::Stop);
                return true;
            }
            Heard::Wake => self.greet(clip),
            Heard::Name(name) => self.learn(name, clip),
            Heard::WhoAmI if self.people.is_some() => self.look_up(Why::WhoAmI, clip.pcm),
            Heard::Play(play) if !look => self.play(play),
            Heard::GoTo(place) if self.room.as_ref().is_some_and(|room| room.knows(&place, self.duck.0)) => self.talk.going = Some(place),
            Heard::Home(order) if self.home.is_some() => {
                let said = self.home.as_mut().map(|home| home.order(&order));
                if let Some(Ok(words) | Err(words)) = said {
                    self.tell(words);
                }
            }
            Heard::BigBrain(question) if self.asks != Asks::LocalOnly => self.ponder(question),
            Heard::BigBrain(question) => self.ask_model(&question, look),
            Heard::Ask(question) if self.asks == Asks::Always && !look && is_question(&question) => self.ponder(question),
            Heard::Ask(question) => self.ask_model(&question, look),
            Heard::WhoAmI | Heard::Play(_) | Heard::GoTo(_) | Heard::Home(_) => self.ask_model(text, look),
        }
        walked
    }

    /// Says something that is not from a model.
    pub fn tell(&mut self, words: String) {
        self.log.add(Who::Duck, words.as_str());
        if self.speaks {
            self.acts.push(Act::Say(words));
        }
    }

    fn quick(&mut self, reply: QuickReply) {
        self.log.add(Who::Duck, reply.text());
        if self.speaks {
            self.acts.push(Act::Quick(reply));
        }
    }

    /// Looks up the newest picture and the clip. Without either, or without anybody to ask, nothing is known.
    fn look_up(&mut self, why: Why, clip: Vec<f32>) {
        let picture = self.sight.clone().filter(|_| self.sees);
        self.talk.lookup += 1;
        let id = self.talk.lookup;
        match &mut self.people {
            Some(people) if picture.is_some() || !clip.is_empty() => {
                people.meet(id, picture, clip);
                self.talk.lookups.push((id, why));
            }
            _ => self.know(why, None, Traits::default()),
        }
    }

    /// It was called by its name.
    fn greet(&mut self, clip: Clip) {
        if self.duck.0 == DuckSource::Sim {
            self.acts.push(Act::Call(Call::Chirp));
        } else {
            // The robot's own eyes look for whoever called, sooner than a picture is here.
            self.acts.push(Act::Send(UiCmd::WakeScan));
            self.companion.yield_to_robot(self.talk.at);
        }
        let heard = clip.ended;
        if let Some(name) = self.talk.person().map(String::from) {
            // They were talking just now. Whether it is still them is looked up behind the reply.
            self.reply_yes(Some(name), heard);
            if !clip.pcm.is_empty() {
                self.look_up(Why::Speaker, clip.pcm);
            }
            return;
        }
        self.look_up(Why::Wake { heard, until: self.talk.at + KNOWS_WITHIN }, clip.pcm);
    }

    fn reply_yes(&mut self, name: Option<String>, heard: Option<Instant>) {
        self.quick(name.map_or(QuickReply::Yes, QuickReply::YesTo));
        self.note_latency(heard);
    }

    fn note_latency(&mut self, heard: Option<Instant>) {
        if let Some(heard) = heard {
            self.log.add(Who::Note, format!("Answered {} ms after the last word.", heard.elapsed().as_millis()));
        }
    }

    /// What a look at a face and a voice brought.
    fn know(&mut self, why: Why, who: Option<String>, traits: Traits) {
        if let Some(name) = &who {
            self.talk.person = Some((name.clone(), self.talk.at));
            self.mind.borrow_mut().name_speaker(name);
        }
        let is_seen = traits.face.is_some() || traits.voice.is_some();
        match why {
            Why::Speaker => {}
            Why::Wake { heard, .. } => {
                let may_ask = is_seen && self.talk.asked_name.is_none_or(|at| self.talk.at - at > ASKS_AGAIN);
                if who.is_some() || !may_ask {
                    return self.reply_yes(who, heard);
                }
                self.quick(QuickReply::WhoAreYou);
                self.note_latency(heard);
                self.await_name(traits);
            }
            Why::WhoAmI => match who {
                Some(name) => self.tell(format!("You are {name}, of course!")),
                None if is_seen => {
                    self.tell("I don't know you yet. Who are you?".into());
                    self.await_name(traits);
                }
                None => self.tell("Hmm, I can't see or hear you well enough to tell.".into()),
            },
            Why::Learn(name) => {
                let has_face = traits.face.is_some();
                if let Some(people) = self.people.as_mut().filter(|_| is_seen) {
                    people.enroll(&name, traits);
                }
                if has_face {
                    self.talk.faceless = None;
                } else if let Some(faceless) = self.talk.faceless.as_mut().filter(|faceless| !faceless.asked) {
                    // From now on, as it is only now that they know.
                    (faceless.asked, faceless.until) = (true, self.talk.at + FACE_WITHIN);
                    self.tell(format!("Look at my camera so I can remember you, {name}!"));
                }
            }
        }
    }

    fn await_name(&mut self, traits: Traits) {
        self.talk.asked_name = Some(self.talk.at);
        self.talk.stranger = Some(Stranger { traits, until: self.talk.at + NAME_WITHIN });
    }

    /// Whoever talks has told their name.
    fn learn(&mut self, name: String, clip: Clip) {
        // Whoever tells a name long after the duck asked may be somebody else than the one it saw then.
        let before = self.talk.stranger.take().filter(|stranger| self.talk.at < stranger.until).map(|stranger| stranger.traits).unwrap_or_default();
        self.talk.person = Some((name.clone(), self.talk.at));
        self.tell(format!("Nice to meet you, {name}!"));
        let Some(people) = &mut self.people else { return };
        let has_face = before.face.is_some();
        if has_face || before.voice.is_some() {
            people.enroll(&name, before);
        }
        if !has_face && self.sight.is_some() && self.sees {
            self.talk.faceless = Some(Faceless { name: name.clone(), until: self.talk.at + FACE_WITHIN, asked: false });
        }
        self.look_up(Why::Learn(name), clip.pcm);
    }

    /// Forgets somebody for good: also what is still being looked up, which would bring them back.
    pub fn forget_person(&mut self, name: &str) {
        if let Some(people) = &mut self.people {
            people.forget(name);
        }
        self.talk.forgotten = self.talk.lookup;
        (self.talk.faceless, self.talk.stranger, self.talk.person) = (None, None, None);
        self.mouth.forget(name);
    }

    /// Begins a game that was asked for in so many words.
    fn play(&mut self, play: Play) {
        let needs_person = matches!(play, Play::ComeOver | Play::FollowMe);
        let is_sim = self.duck.0 == DuckSource::Sim;
        let refused = match play {
            _ if self.was_stopped => Some("I can't move, the red stop button is on!"),
            _ if play != Play::Dance && self.companion.is_docked() => Some("I'm in desk mode, so only my head can move!"),
            _ if !is_sim && !self.duck.1 => Some("My robot body isn't here right now!"),
            _ if needs_person && !(self.companion.trackers.person || self.companion.person.is_some() || is_sim && self.viewer.is_some()) => Some("I want to, but I can't see where you are!"),
            Play::KickBall if !(is_sim || self.companion.trackers.ball || self.companion.ball.is_some()) => Some("I want to, but I can't see a ball!"),
            _ => None,
        };
        if let Some(why) = refused {
            return self.tell(why.into());
        }
        let walked = self.halt_room("a game began");
        self.stand_after(walked);
        self.companion.begin(play);
        self.talk.said_play_until = self.talk.at + 3.;
        self.quick(match play {
            Play::ComeOver => QuickReply::Coming,
            Play::FollowMe => QuickReply::Following,
            Play::KickBall => QuickReply::KickBall,
            Play::Dance => QuickReply::Dancing,
        });
    }

    /// Asks the big brain, and says something meanwhile. Only what [`clean`] leaves of the question goes out.
    pub(super) fn ponder(&mut self, question: String) {
        let names = self.people.iter().flat_map(|people| people.known()).map(|known| known.name.as_str()).chain(self.talk.person.iter().map(|(name, _)| name.as_str()));
        let asked = clean(&question, names);
        self.unspoken.clear();
        self.has_spoken = false;
        self.quick(QuickReply::Thinking);
        let provider = PROVIDERS[self.provider.min(PROVIDERS.len() - 1)];
        // After this the answer is a line of its own.
        self.log.add(Who::Note, format!("Asked {}: {asked}", provider.name));
        // A new session each time: the one before knows what was asked then.
        let big = (self.start_big)(provider, self.wake.clone());
        big.ask(asked);
        self.big = Some(big);
        self.turn = Turn::Ponders { question, until: self.talk.at + PATIENCE };
    }

    /// Another big brain is asked from now on.
    pub fn choose_provider(&mut self, provider: usize) {
        if provider != self.provider {
            if matches!(self.turn, Turn::Ponders { .. }) {
                self.end_turn(None);
            }
            (self.provider, self.big) = (provider, None);
        }
    }

    pub(super) fn hear_big(&mut self) {
        for event in self.big.as_ref().map(|big| big.poll()).unwrap_or_default() {
            let Turn::Ponders { until, .. } = &mut self.turn else { return };
            match event {
                ChatEvent::Delta(text) => {
                    // It has begun; a slow ending is no reason to begin anew.
                    *until = f64::INFINITY;
                    self.told.get_or_insert_default().push_str(&text);
                    self.go_on(&text);
                }
                ChatEvent::TurnDone { .. } => {
                    self.speak(true);
                    if !self.has_begun() {
                        return self.answer_here("it said nothing");
                    }
                    self.phase.clear();
                    (self.turn, self.big) = (Turn::None, None);
                }
                ChatEvent::Failed(why) => return self.answer_here(&why),
                ChatEvent::ContextFull => return self.answer_here("the question was too long"),
                ChatEvent::Loading { phase, .. } | ChatEvent::Working(phase) => self.phase = phase,
                ChatEvent::Ready { .. } | ChatEvent::ToolCall { .. } => {}
            }
        }
        if matches!(self.turn, Turn::Ponders { until, .. } if self.talk.at > until) {
            if let Some(big) = &self.big {
                big.stop();
            }
            self.answer_here("it took too long");
        }
    }

    /// The big brain has said something in this turn.
    fn has_begun(&self) -> bool {
        matches!(self.turn, Turn::Ponders { until, .. } if until == f64::INFINITY)
    }

    /// The big brain has no answer. If it had not begun with one, the local model gives its own.
    fn answer_here(&mut self, why: &str) {
        self.big = None;
        self.log.add(Who::Note, format!("The big brain does not answer: {why}"));
        let had_begun = self.has_begun();
        self.phase.clear();
        self.unspoken.clear();
        let Turn::Ponders { question, .. } = std::mem::take(&mut self.turn) else { return };
        if !had_begun {
            self.told = None;
            self.ask_model(&question, false);
        }
    }

    /// The question with what the model could not know otherwise.
    pub(super) fn with_notes(&mut self, question: String) -> String {
        let mut notes = Vec::new();
        notes.extend(self.talk.person().map(|name| format!("{name} is talking to you.")));
        notes.extend(self.told.take().map(|told| format!("You have just told them: {told}")));
        let packet = self.mind.borrow().packet_for_planner(self.talk.at).filter(|_| self.plans);
        let around = packet.or_else(|| self.room.as_ref().and_then(|room| room.summary(self.shown.as_ref()?, self.talk.at)));
        notes.extend(around.map(|room| format!("Around you: {room}")));
        if notes.is_empty() { question } else { format!("{question}\n\n[{}]", notes.join(" ")) }
    }

    /// What is being said is for the duck. An open microphone hears much that is not, until its name is among
    /// the words so far: it need not wait for the end of the sentence.
    pub(super) fn is_addressed(&self) -> bool {
        self.ears.mic != Mic::Open || self.talk.is_awake() || self.talk.awaits_name() || self.ears.partial_wake_hit()
    }

    /// What the map knows of people and the ball is what the companion looks at and plays with.
    pub(super) fn look_at_room(&mut self, now: &Now) {
        if let Some(room) = &mut self.room {
            self.shown = Some(*now.duck);
            room.sense(now.duck, now.at);
            let (person, ball, trackers) = room.sightings(now.duck, now.at);
            self.companion.trackers = trackers;
            (self.companion.frontier, self.companion.thing) = room.wonders(now.duck, now.at);
            // Of two sightings the newer one counts; the companion lets them grow old by itself.
            let newer = |new: Option<Sighting>, old: Option<Sighting>| new.filter(|new| old.is_none_or(|old| new.age_s <= old.age_s)).or(old);
            (self.companion.person, self.companion.ball) = (newer(person, self.companion.person), newer(ball, self.companion.ball));
        }
        // In the simulator the person is whoever looks at it.
        let plays = matches!(self.companion.engine.playing(), Some(Play::ComeOver | Play::FollowMe));
        let attends = plays || !self.turn.is_none() || self.talk.is_awake() || self.is_addressed() && (self.ears.hears() || self.ears.awaits());
        if let Some(at) = self.viewer.filter(|_| now.duck.source == DuckSource::Sim && attends) {
            self.companion.person = Some(Sighting { at, age_s: 0. });
        }
        // Whoever talks is looked at, whether it is to the duck or not.
        if let Some(from) = self.ears.take_direction() {
            self.companion.hear_voice(from, now);
            self.mind.borrow_mut().hear_voice(from.left, now.at);
        }
    }

    /// The rest of a frame: who was recognised, where it was sent, and how long it still listens.
    pub(super) fn talk_on(&mut self, now: &Now, voice: &Voice) {
        let at = now.at;
        let mut events = std::mem::take(&mut self.talk.events);
        if let Some(people) = &mut self.people {
            people.poll(&mut events);
        }
        for event in events.drain(..) {
            self.hear_people(event);
        }
        self.talk.events = events;
        // Nobody waits longer than that for a "yes".
        while let Some(late) = self.talk.lookups.iter().position(|(_, why)| matches!(why, Why::Wake { until, .. } if at >= *until)) {
            if let Why::Wake { heard, .. } = std::mem::replace(&mut self.talk.lookups[late].1, Why::Speaker) {
                self.reply_yes(None, heard);
            }
        }
        if let Some(words) = self.talk.going.take() {
            let walked = self.companion.stop() | self.halt_room("it was sent elsewhere") | self.runner.stop_walks("it was sent elsewhere", at);
            self.stand_after(walked);
            let went = self.room.as_mut().map(|room| room.go_to(&words, &Now { docked: self.companion.is_docked(), ..*now }, &mut self.acts));
            match went {
                Some(Ok(())) => self.tell(format!("Yes! Off to the {words}!")),
                Some(Err(why)) => self.cannot_go(&why),
                None => {}
            }
        }
        if self.runner.walks() && self.room.as_ref().is_some_and(|room| room.is_busy()) {
            let walked = self.halt_room("another walk began");
            self.stand_after(walked);
        }
        let docked = self.companion.is_docked();
        match self.room.as_mut().and_then(|room| room.tick(&Now { docked, ..*now }, &mut self.acts)) {
            Some(Ended::ForModel(number, reply)) => self.runner.answer(number, reply),
            Some(Ended::ForPerson(reply)) if reply.1 => self.cannot_go(&why_of(&reply)),
            Some(Ended::ForPerson(_)) => self.tell("Here I am!".into()),
            None => {}
        }
        self.look_for_faces(at);
        let is_busy = self.mouth.is_speaking(voice) || !self.turn.is_none() || self.ears.hears() || self.ears.awaits() || !self.talk.lookups.is_empty();
        if self.talk.is_engaged && is_busy {
            self.talk.awake_until = self.talk.awake_until.max(at + AFTER_SPEECH);
            if let Some(stranger) = self.talk.stranger.as_mut().filter(|_| self.mouth.is_speaking(voice)) {
                stranger.until = at + NAME_WITHIN;
            }
            if let Some((_, last)) = &mut self.talk.person {
                *last = at;
            }
        }
        if self.talk.is_engaged && !self.talk.is_awake() {
            (self.talk.is_engaged, self.talk.stranger) = (false, None);
        }
    }

    fn cannot_go(&mut self, why: &str) {
        self.log.add(Who::Note, format!("It does not go there: {why}."));
        self.tell("Hmm, I can't get there right now.".into());
    }

    fn hear_people(&mut self, event: PeopleEvent) {
        match event {
            PeopleEvent::Met { id, who, traits } => {
                let Some(at) = self.talk.lookups.iter().position(|(of, _)| *of == id) else { return };
                let (_, why) = self.talk.lookups.swap_remove(at);
                if id <= self.talk.forgotten {
                    // Whoever waits for a word gets one, but nobody is known or remembered by it.
                    if !matches!(why, Why::Learn(_)) {
                        self.know(why, None, Traits::default());
                    }
                    return;
                }
                self.know(why, who.map(|who| who.name), traits);
            }
            PeopleEvent::Enrolled { result: Err(why), name, .. } => self.log.add(Who::Note, format!("{name} is not remembered: {why}")),
            PeopleEvent::Enrolled { name, has_face, has_voice, .. } => {
                let by = match (has_face, has_voice) {
                    (true, true) => "face and voice",
                    (true, false) => "face",
                    _ => "voice",
                };
                self.log.add(Who::Note, format!("{name} is remembered by {by}, on this computer only."));
            }
            PeopleEvent::Faces(faces) => self.notice_faces(&faces),
            PeopleEvent::Changed => self.prime(),
            PeopleEvent::Trouble(why) => self.log.add(Who::Note, why),
        }
    }

    /// Has the quick replies made, once somebody may need them.
    pub fn prime(&mut self) {
        if self.speaks && self.ears.mic != Mic::Off && !self.omni_active() {
            let names: Vec<_> = self.people.iter().flat_map(|people| people.known()).map(|known| known.name.clone()).collect();
            self.mouth.prime(names, &self.wake);
        }
    }

    /// The duck speaks with that voice from now on, and lets it be heard.
    pub fn choose_voice(&mut self, id: &str, mut voice: Option<&mut Voice>) {
        self.mouth.choose(id, voice.as_deref_mut());
        if self.speaks {
            self.mouth.sample(voice, &self.wake);
        }
        self.prime();
    }

    /// Looks who is there when nothing else goes on, and at whoever has a name but no face yet.
    fn look_for_faces(&mut self, at: f64) {
        let Some(sight) = self.sight.clone().filter(|sight| self.sees && sight.seq != self.talk.watched.0) else { return };
        // A face that is wanted for a name comes first.
        self.talk.faceless.take_if(|faceless| at > faceless.until);
        if let Some(name) = self.talk.faceless.as_ref().map(|faceless| faceless.name.clone()) {
            if !self.talk.lookups.iter().any(|(_, why)| matches!(why, Why::Learn(_))) {
                self.talk.watched.0 = sight.seq;
                self.look_up(Why::Learn(name), Vec::new());
            }
            return;
        }
        if at - self.talk.watched.1 < WATCHES_EVERY {
            return;
        }
        self.talk.watched = (sight.seq, at);
        // A few hundred of its bytes tell how bright it is.
        let step = (sight.rgb.len() / 600).max(1);
        let (sum, count) = sight.rgb.iter().step_by(step).fold((0u32, 0u32), |(sum, count), v| (sum + u32::from(*v), count + 1));
        self.companion.dark = count > 0 && sum / count < 10;
        if let Some(people) = self.people.as_mut().filter(|_| self.turn.is_none()) {
            people.watch(sight);
        }
    }

    /// Somebody is in view: now and then it turns to them by itself.
    fn notice_faces(&mut self, faces: &[crate::people::Seen]) {
        let (Some(face), Some(sight)) = (faces.first(), &self.sight) else { return };
        let is_calm = self.turn.is_none() && self.companion.engine.playing().is_none() && self.room.as_ref().is_none_or(|room| !room.is_busy());
        if !is_calm || self.talk.at - self.talk.glanced < GLANCES_EVERY || sight.height == 0 {
            return;
        }
        // Somebody who talks is not left for somebody who is only there.
        if self.companion.hears_voice(self.talk.at) {
            return;
        }
        self.talk.glanced = self.talk.at;
        let up = (super::room::Room::config().camera_field.to_radians() / 2.).tan();
        let side = up * sight.width as f32 / sight.height as f32;
        let [left, top, right, bottom] = face.place;
        self.companion.look_toward(((1. - left - right) * side).atan(), ((1. - top - bottom) * up).atan());
    }

    /// Walks to where somebody clicked on the floor.
    pub fn go_to_floor(&mut self, at: [f32; 2], now: &Now) -> Result<(), String> {
        const WHY: &str = "the operator sent it elsewhere";
        let walked = self.companion.stop() | self.halt_room(WHY) | self.runner.stop_walks(WHY, now.at);
        self.stand_after(walked);
        let docked = self.companion.is_docked();
        self.room.as_mut().ok_or("there is no map of the room")?.go_to_floor(at, &Now { docked, ..*now }, &mut self.acts)
    }

    /// The home wants it to dance, and has said so already.
    pub fn begin_dance(&mut self) {
        if self.was_stopped || self.duck.0 == DuckSource::LiveLink && !self.duck.1 {
            return;
        }
        let walked = self.halt_room("a game began") | self.runner.stop_walks("a game began", self.talk.at);
        self.stand_after(walked);
        self.companion.begin(Play::Dance);
        self.talk.said_play_until = self.talk.at + 3.;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{brain, call, done, now, Script, Told};
    use super::*;
    use crate::ai::frontier::TOOL;
    use crate::ai::room::{Places, Room};
    use crate::ai::tools::stands_still;
    use crate::ai::voice::{Direction, Source};
    use crate::home::HomeOrder;
    use crate::types::DuckSnapshot;
    use crate::people::People;
    use crate::world::{World, WorldSnapshot};
    use makepad_ai_speech::voiceprint::VOICEPRINT_DIM;
    use std::cell::RefCell;
    use crate::stream::video_router::StampedFrame;
    use std::rc::Rc;
    use std::sync::Arc;

    /// One that may speak: what it wants to say is in its acts, and no engine is asked before the app does them.
    fn talker() -> (Brain, Script, DuckSnapshot, Voice) {
        let (mut brain, script, duck, voice) = brain();
        brain.speaks = true;
        (brain, script, duck, voice)
    }

    /// Every question for the big brain goes to this one.
    fn asks_only(brain: &mut Brain, big: &Script) {
        let big = big.clone();
        brain.start_big = Box::new(move |_, _| Box::new(big.clone()));
    }

    fn voice_of_somebody() -> Traits {
        Traits { voice: Some(Box::new([0.; VOICEPRINT_DIM])), ..Traits::default() }
    }

    fn quick(brain: &mut Brain) -> Vec<QuickReply> {
        brain.acts.drain(..).filter_map(|act| if let Act::Quick(reply) = act { Some(reply) } else { None }).collect()
    }

    fn said(brain: &mut Brain) -> Vec<String> {
        brain.acts.drain(..).filter_map(|act| if let Act::Say(text) = act { Some(text) } else { None }).collect()
    }

    #[test]
    fn a_call_by_its_name_is_answered_at_once_and_names_whom_it_knows() {
        let (mut brain, script, ..) = talker();
        brain.ask("Hey Elvis!", false, None);
        assert_eq!(quick(&mut brain), [QuickReply::Yes]);
        brain.know(Why::Wake { heard: None, until: 0. }, Some("Mia".into()), Traits::default());
        assert_eq!(quick(&mut brain), [QuickReply::YesTo("Mia".into())]);
        brain.ask("Elvis?", false, None);
        assert_eq!(quick(&mut brain), [QuickReply::YesTo("Mia".into())], "she was here just now");
        assert!(script.told().is_empty() && !brain.is_busy(), "no model is asked for that");
    }

    #[test]
    fn a_robot_called_by_its_name_looks_for_whoever_called() {
        let scans = |brain: &mut Brain| brain.acts.drain(..).filter(|act| *act == Act::Send(UiCmd::WakeScan)).count();
        for (source, text, wanted) in [(DuckSource::LiveLink, "Hey Elvis!", 1), (DuckSource::LiveLink, "Why is the sky blue?", 0), (DuckSource::Sim, "Hey Elvis!", 0)] {
            let (mut brain, ..) = talker();
            brain.duck = (source, source == DuckSource::LiveLink, 1);
            brain.ask(text, false, None);
            assert_eq!(scans(&mut brain), wanted, "{source:?}: {text}");
        }
    }

    #[test]
    fn a_stranger_is_asked_once_and_a_bare_name_is_all_it_takes() {
        let (mut brain, script, duck, mut voice) = talker();
        let wake = || Why::Wake { heard: None, until: 0. };
        brain.know(wake(), None, voice_of_somebody());
        assert_eq!((quick(&mut brain), brain.talk.awaits_name()), (vec![QuickReply::WhoAreYou], true));
        brain.ask("Max", false, None);
        assert_eq!(said(&mut brain), ["Nice to meet you, Max!"]);
        assert!(script.told().is_empty() && !brain.talk.awaits_name());
        assert_eq!(brain.talk.person(), Some("Max"));
        brain.ask("Who am I?", false, None);
        assert_eq!(script.told().len(), 1, "without a memory for people the model does what it can");

        // Somebody who does not tell their name is left in peace.
        let (mut brain, script, ..) = talker();
        brain.know(wake(), None, voice_of_somebody());
        quick(&mut brain);
        brain.tick(&now(NAME_WITHIN + 1., &duck), &mut voice);
        assert!(!brain.talk.awaits_name());
        brain.know(wake(), None, voice_of_somebody());
        assert_eq!(quick(&mut brain), [QuickReply::Yes]);
        brain.ask("Max", false, None);
        assert_eq!(script.told(), [Told::Ask("Max".into())], "nobody asked for a name any more");
    }

    #[test]
    fn an_open_microphone_answers_only_what_is_meant_for_it() {
        let (mut brain, script, duck, mut voice) = talker();
        let mut hear = |brain: &mut Brain, text: &str| {
            brain.hear(text, Clip { source: Source::Room, ..Clip::default() }, &mut voice)
        };
        for text in ["What is for dinner?", "Thank you.", "Come here", "Stop!"] {
            assert!(!hear(&mut brain, text) && brain.acts.is_empty(), "{text}");
        }
        let mut log = String::new();
        assert!(script.told().is_empty() && !brain.take_log(&mut log), "nor is it written down: {log}");
        hear(&mut brain, "Hey Elvis, why is the sky blue?");
        assert_eq!(script.told().len(), 1);
        // It has been called: for a while it is meant without its name. A breath is not a word.
        hear(&mut brain, "you");
        assert!(script.told().is_empty());
        hear(&mut brain, "And why is grass green?");
        assert_eq!(script.told().len(), 2, "the first question is broken off for the second");
        brain.tick(&now(0.9, &duck), &mut Voice::new().0);
        script.says([done(0)]);
        brain.tick(&now(1., &duck), &mut Voice::new().0);
        // It listens for that long after it was last busy, and then no more.
        brain.tick(&now(AFTER_SPEECH - 1., &duck), &mut Voice::new().0);
        assert!(brain.talk.is_awake());
        brain.tick(&now(AFTER_SPEECH + 2., &duck), &mut Voice::new().0);
        assert!(!brain.talk.is_awake());
        hear(&mut brain, "And why is it wet?");
        assert!(script.told().is_empty());
        assert!(hear(&mut brain, "Elvis, stop!"));
    }

    #[test]
    fn it_looks_up_as_soon_as_its_name_is_among_the_words() {
        let (mut brain, _, duck, _) = talker();
        brain.ears.mic = Mic::Open;
        brain.viewer = Some([1., 0., 1.]);
        brain.ears.hear_somebody("what is for");
        brain.look_at_room(&now(1., &duck));
        assert!(!brain.is_addressed() && brain.companion.person.is_none(), "others talk to each other");
        brain.ears.hear_somebody("hey elvis what is");
        brain.look_at_room(&now(1.1, &duck));
        assert!(brain.is_addressed() && brain.companion.person.is_some());
    }

    #[test]
    fn games_and_lights_need_no_model() {
        let (mut brain, script, _, mut voice) = talker();
        brain.viewer = Some([1., 0., 1.]);
        for (text, play, reply) in [
            ("Elvis, come here!", Play::ComeOver, QuickReply::Coming), ("Follow me", Play::FollowMe, QuickReply::Following),
            ("Kick the ball!", Play::KickBall, QuickReply::KickBall), ("Hey Elvis, let's dance!", Play::Dance, QuickReply::Dancing),
        ] {
            brain.ask(text, false, None);
            assert_eq!((brain.companion.engine.playing(), quick(&mut brain)), (Some(play), vec![reply]), "{text}");
        }
        assert!(brain.ask("Hey Elvis, stop!", false, Some(&mut voice)));
        assert_eq!((brain.companion.engine.playing(), quick(&mut brain)), (None, vec![QuickReply::Stop]));
        assert!(script.told().is_empty());
        assert!(matches!(understand("Elvis, turn off the lights", false).0, Heard::Home(HomeOrder::Set { .. })));

        // On its charger or a desk only the head may play.
        brain.companion.idle = crate::companion::host::Idle::HeadOnly;
        brain.ask("Come here!", false, None);
        assert_eq!((brain.companion.engine.playing(), said(&mut brain).len()), (None, 1));
        brain.ask("Dance!", false, None);
        assert_eq!(brain.companion.engine.playing(), Some(Play::Dance));
        // And while it is stopped, nothing.
        brain.on_estop(None);
        brain.ask("Dance!", false, None);
        assert_eq!((brain.companion.engine.playing(), said(&mut brain).len()), (None, 1));
    }

    #[test]
    fn docked_it_moves_nothing_but_its_head_whatever_it_is_asked() {
        let (mut brain, script, duck, mut voice) = talker();
        brain.companion.idle = crate::companion::host::Idle::HeadOnly;
        brain.ask("Surprise me", false, None);
        script.says([
            call("walk", &[("vx", "0.1"), ("duration_s", "2")]), call("run_skill", &[("skill", "kick_left")]), call("come_over", &[]), call("set_body_pose", &[("height", "-0.01")]),
            call("look_head", &[("head_yaw", "0.4")]), done(5),
        ]);
        let mut head = 0f32;
        for frame in 0..60 * 30 {
            brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
            for act in brain.acts.drain(..) {
                let Act::Send(command) = act else { continue };
                match command.unscoped() {
                    UiCmd::Drive(stick) => assert_eq!(stick.speeds, [0.; 3]),
                    UiCmd::Skill(_) | UiCmd::BodyPose(_) | UiCmd::WalkTo(_) => panic!("{command:?}"),
                    UiCmd::Head([_, _, yaw, _]) => head = head.max(yaw.abs()),
                    _ => {}
                }
            }
        }
        assert!(head > 0.05, "its head lives: {head}");
        let told = script.told();
        assert!(matches!(&told[..], [Told::Ask(_), Told::Answer(errors)] if errors[..4] == [true; 4]), "{told:?}");
    }

    #[test]
    fn the_big_brain_hears_the_question_and_nobodys_name_and_never_holds_up_a_stop() {
        let (mut brain, script, duck, mut voice) = talker();
        let big = Script::default();
        asks_only(&mut brain, &big);
        brain.know(Why::Speaker, Some("Mia".into()), voice_of_somebody());
        brain.ask("Hey Elvis, ask the big brain why Mia can not see atoms", false, None);
        assert_eq!(quick(&mut brain), [QuickReply::Thinking]);
        let asked = big.told();
        let [Told::Ask(question)] = &asked[..] else { panic!("{asked:?}") };
        assert!(question.contains("atoms") && !question.contains("Mia") && !question.contains('['), "{question}");
        assert!(script.told().is_empty());
        big.says([ChatEvent::Delta("Atoms are **tiny**! ".into()), ChatEvent::Delta("Even smaller than".into())]);
        brain.tick(&now(1., &duck), &mut voice);
        assert_eq!((brain.unspoken.as_str(), brain.has_spoken), (" Even smaller than", true), "it speaks sentence by sentence");
        big.says([ChatEvent::Delta(" dust. ".into())]);
        assert!(brain.ask("Elvis, stop!", false, Some(&mut voice)));
        assert_eq!((big.told(), brain.is_busy(), quick(&mut brain)), (vec![Told::Stop], false, vec![QuickReply::Stop]));

        // The model may hand a question on by itself; the local one knows afterwards what was said.
        brain.told = None;
        brain.ask("Why do stars twinkle?", false, None);
        script.says([call(TOOL, &[("question", "Why do stars twinkle?")]), done(1)]);
        brain.tick(&now(2., &duck), &mut voice);
        assert_eq!(big.told(), [Told::Ask("Why do stars twinkle?".into())]);
        big.says([ChatEvent::Delta("The air wobbles.".into()), done(0)]);
        brain.tick(&now(3., &duck), &mut voice);
        assert!(!brain.is_busy());
        script.told();
        brain.ask("And planets?", false, None);
        assert!(matches!(&script.told()[..], [Told::Ask(text)] if text.contains("The air wobbles.")));
    }

    #[test]
    fn each_question_for_the_big_brain_is_the_only_one_it_knows() {
        let (mut brain, _script, duck, mut voice) = talker();
        let bigs = Rc::new(RefCell::new(Vec::<Script>::new()));
        let started = bigs.clone();
        brain.start_big = Box::new(move |_, _| {
            started.borrow_mut().push(Script::default());
            Box::new(started.borrow().last().unwrap().clone())
        });
        brain.asks = Asks::Always;
        for (i, question) in ["Why is the sea salty?", "Why is the sky blue?"].into_iter().enumerate() {
            brain.ask(question, false, None);
            let big = bigs.borrow()[i].clone();
            assert_eq!((bigs.borrow().len(), big.told()), (i + 1, vec![Told::Ask(question.into())]));
            big.says([ChatEvent::Delta("Because.".into()), done(0)]);
            brain.tick(&now(1. + i as f64, &duck), &mut voice);
            assert!(!brain.is_busy() && brain.big.is_none());
        }
    }

    #[test]
    fn whoever_is_forgotten_does_not_come_back_with_what_was_under_way() {
        let (mut brain, _script, duck, mut voice) = talker();
        let (people, mut asked) = People::detached();
        (brain.people, brain.sight) = (Some(people), Some(Default::default()));
        brain.learn("Max".into(), Clip { pcm: vec![0.1; 16_000], ..Clip::default() });
        assert_eq!((asked(), brain.talk.faceless.is_some()), (vec!["meet 1".into()], true));
        brain.forget_person("Max");
        assert!(brain.talk.faceless.is_none() && brain.talk.person().is_none());
        brain.hear_people(PeopleEvent::Met { id: 1, who: None, traits: voice_of_somebody() });
        brain.tick(&now(1., &duck), &mut voice);
        assert_eq!(asked().iter().filter(|task| *task != "watch").collect::<Vec<_>>(), ["forget Max"], "and nobody is enrolled");
        // Whoever tells their name afterwards is remembered.
        brain.sight = None;
        brain.learn("Mia".into(), Clip { pcm: vec![0.1; 16_000], ..Clip::default() });
        brain.hear_people(PeopleEvent::Met { id: brain.talk.lookup, who: None, traits: voice_of_somebody() });
        assert_eq!(asked().last().map(String::as_str), Some("enroll Mia"));
    }

    #[test]
    fn a_name_told_too_late_is_not_given_to_whom_it_saw_then() {
        for (late, enrolls) in [(0., true), (NAME_WITHIN + 0.1, false)] {
            let (mut brain, ..) = talker();
            let (people, mut asked) = People::detached();
            brain.people = Some(people);
            brain.await_name(voice_of_somebody());
            brain.talk.at += late;
            brain.learn("Max".into(), Clip::default());
            assert_eq!(asked().contains(&"enroll Max".to_string()), enrolls, "{late} s later");
        }
    }

    #[test]
    fn a_face_does_not_take_its_look_away_from_a_voice_that_it_has_just_heard() {
        let (mut brain, _script, duck, _) = talker();
        brain.sight = Some(Arc::new(StampedFrame { width: 640, height: 360, ..Default::default() }));
        let face = [crate::people::Seen { place: [0.1, 0.2, 0.2, 0.4], name: None }];
        let mut look = |at: f64, voice: Option<f32>| {
            brain.talk.at = at;
            if let Some(left) = voice {
                brain.companion.hear_voice(Direction { left, is_onset: true }, &now(at, &duck));
            }
            brain.notice_faces(&face);
            brain.talk.glanced == at
        };
        assert!(look(20., None), "nobody talks");
        assert!(!look(40., Some(-0.7)) && !look(42., None) && !look(44., Some(0.4)) && !look(48., None));
        assert!(look(50., None), "nobody has for a while");
    }

    #[test]
    fn a_second_call_does_not_keep_a_stranger_for_whoever_comes_next() {
        let (mut brain, _script, duck, mut voice) = talker();
        let (people, mut asked) = People::detached();
        brain.people = Some(people);
        brain.tick(&now(0., &duck), &mut voice);
        brain.know(Why::Wake { heard: None, until: 0. }, None, voice_of_somebody());
        assert!(brain.talk.awaits_name());
        // Nothing for longer than it waits. Then somebody calls it, and while it speaks they say who they are.
        assert!(voice.speak_pcm(&[0.; 24_000]) > 0 && voice.is_speaking());
        brain.tick(&now(NAME_WITHIN + 0.1, &duck), &mut voice);
        assert!(brain.talk.stranger.is_none(), "not kept by its own voice");
        brain.ask("Hey Elvis!", false, None);
        brain.tick(&now(NAME_WITHIN + 0.2, &duck), &mut voice);
        brain.ask("My name is Max", false, None);
        brain.tick(&now(NAME_WITHIN + 0.3, &duck), &mut voice);
        assert!(!asked().contains(&"enroll Max".to_string()));

        // The same where the call comes before the next frame.
        brain.await_name(voice_of_somebody());
        brain.talk.at += NAME_WITHIN + 0.1;
        brain.ask("Hey Elvis!", false, None);
        assert!(brain.talk.stranger.is_none());
    }

    #[test]
    fn what_is_typed_counts_from_when_it_was_typed_and_not_from_the_last_frame() {
        for (late, enrolls) in [(NAME_WITHIN - 0.1, true), (NAME_WITHIN + 0.1, false)] {
            for text in ["My name is Max", "Max"] {
                let (mut brain, _script, duck, mut voice) = talker();
                let (people, mut asked) = People::detached();
                brain.people = Some(people);
                brain.tick(&now(1., &duck), &mut voice);
                brain.await_name(voice_of_somebody());
                // No frame comes in between.
                brain.ask_at(1. + late, text, false, None);
                assert_eq!(asked().contains(&"enroll Max".to_string()), enrolls, "{text}, {late} s later");
                assert!(brain.talk.stranger.is_none());
            }
        }
    }

    #[test]
    fn of_what_is_heard_while_it_speaks_only_a_stop_counts() {
        let (mut brain, script, _, mut voice) = talker();
        brain.companion.begin(Play::Dance);
        let clip = || Clip { source: Source::Room, over_speech: true, ..Clip::default() };
        for text in ["Elvis, follow me!", "Hey Elvis!", "Elvis, why is the sky blue?"] {
            assert!(!brain.hear(text, clip(), &mut voice) && brain.acts.is_empty(), "{text}");
        }
        assert_eq!(brain.companion.engine.playing(), Some(Play::Dance));
        assert!(brain.hear("Stop!", clip(), &mut voice));
        assert!(brain.companion.engine.playing().is_none() && script.told().is_empty());
    }

    #[test]
    fn between_a_walk_by_the_map_and_a_game_it_stands_still() {
        let (mut brain, _script, duck, _) = talker();
        let (world, mut tells, _orders) = World::detached();
        tells.publish(WorldSnapshot { at: 1., source: DuckSource::Sim, ..WorldSnapshot::default() });
        brain.room = Some(Room::new(world, Places::default()));
        brain.viewer = Some([1., 0., 1.]);
        let begins: [fn(&mut Brain); 2] = [Brain::begin_dance, |brain| _ = brain.ask("Follow me", false, None)];
        for begin in begins {
            brain.look_at_room(&now(1., &duck));
            brain.go_to_floor([0.5, 0.], &now(1., &duck)).unwrap();
            assert!(brain.is_busy());
            brain.acts.clear();
            begin(&mut brain);
            assert!(brain.acts.first().is_some_and(stands_still), "{:?}", brain.acts);
            assert!(!brain.room.as_ref().unwrap().is_busy());
            brain.stop_moving();
        }
    }

    #[test]
    fn a_silent_big_brain_is_not_waited_for_and_none_is_asked_against_the_operators_will() {
        for fails in [false, true] {
            let (mut brain, script, duck, mut voice) = brain();
            let big = Script::default();
            asks_only(&mut brain, &big);
            brain.asks = Asks::Always;
            brain.tick(&now(0., &duck), &mut voice);
            brain.ask("Why is the sea salty?", false, None);
            assert_eq!((big.told().len(), script.told().len()), (1, 0));
            if fails {
                big.says([ChatEvent::Failed("nobody is logged in".into())]);
            }
            brain.tick(&now(if fails { 0.1 } else { PATIENCE + 0.1 }, &duck), &mut voice);
            assert_eq!(script.told(), [Told::Ask("Why is the sea salty?".into())], "the local one answers");
        }
        let (mut brain, script, ..) = brain();
        let big = Script::default();
        asks_only(&mut brain, &big);
        brain.asks = Asks::LocalOnly;
        brain.ask("Ask the big brain why the sea is salty", false, None);
        assert_eq!((big.told().len(), script.told().len()), (0, 1));
    }
}
