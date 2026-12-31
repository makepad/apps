//! Who is who, by face and by voice. All of it stays in this process and in one file of the operator's:
//! no picture, sound or number of a person goes to a hub, a model or a log.
//!
//! [`People`] is the screen's side. A thread of its own finds and compares; the networks are read there
//! at the first use, and without them the duck simply knows nobody.
mod detector;
mod memory;

use crate::stream::video_router::StampedFrame;
use detector::{Face, FaceFinder};
use makepad_ai_hub::speech::WakeHook;
use makepad_ai_speech::voiceprint::{Voiceprint, VoiceprintEmbedder, VOICEPRINT_MAX_SAMPLES, VOICEPRINT_MIN_SAMPLES};
use makepad_ai_vision::facenet::{FaceBox, FaceEmbedding, FaceNet};
use makepad_widgets::makepad_platform::thread::{SpawnError, ThreadOptions, ThreadSpawner};
use memory::Memory;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;

/// The networks' files, below the folder of all weights.
const FINDER: &str = "face/ultraface-rfb-320/ultraface-rfb-320_raspberry_onnx_original.onnx";
const FACES: &str = "face/facenet-vggface2/facenet_20180402_114759_vggface2.safetensors";
const VOICES: &str = "speech/wespeaker-resnet34-lm";
/// How many of the faces in a picture are given names when nobody asked.
const GLANCES: usize = 4;

fn weights() -> PathBuf {
    makepad_widgets::makepad_platform::home::makepad_home().join("weights")
}

/// What a person is known by. There is no way to print it.
#[derive(Clone, Default)]
pub struct Traits {
    pub face: Option<Box<FaceEmbedding>>,
    pub voice: Option<Box<Voiceprint>>,
}

/// Someone the duck knows, and how many views and samples it has of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub faces: usize,
    pub voices: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whom {
    pub name: String,
    pub by_face: bool,
    pub by_voice: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// The left, top, right and bottom of the face, as shares of the picture.
    pub place: [f32; 4],
    pub name: Option<String>,
}

pub enum PeopleEvent {
    /// The answer to [`People::meet`]. `traits` is what they can be enrolled with.
    Met { id: u64, who: Option<Whom>, traits: Traits },
    /// The answer to [`People::enroll`], with the name as it is kept.
    Enrolled { name: String, has_face: bool, has_voice: bool, result: Result<(), String> },
    /// The faces in the latest picture, the surest first.
    Faces(Vec<Seen>),
    /// [`People::known`] has changed.
    Changed,
    Trouble(String),
}

enum Task {
    Prepare,
    Meet { id: u64, picture: Option<Arc<StampedFrame>>, clip: Vec<f32> },
    Enroll(String, Traits),
    Forget(String),
    Watch(Arc<StampedFrame>),
}

enum Told {
    Event(PeopleEvent),
    Known(Vec<Known>),
}

/// The screen's side. Dropping it ends the thread.
pub struct People {
    tasks: SyncSender<Task>,
    /// Tasks that found no room, in their order.
    waiting: VecDeque<Task>,
    /// Tasks given and not done, but for glances.
    due: Arc<AtomicUsize>,
    /// A glance is under way.
    glances: Arc<AtomicUsize>,
    told: Receiver<Told>,
    known: Vec<Known>,
    is_over: bool,
}

impl People {
    /// `file` is where they are remembered. `wake` is called when there is something to [`Self::poll`].
    pub fn spawn(spawner: &ThreadSpawner, file: PathBuf, wake: WakeHook) -> Result<Self, SpawnError> {
        let ((tasks, taken), (tell, told)) = (sync_channel(8), channel());
        let (due, glances) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let worker = Work { due: due.clone(), tell, wake, finder: Net::Unread, faces: Net::Unread, voices: Net::Unread, weights: weights() };
        let options = ThreadOptions { name: Some("duck-people".into()), ..Default::default() };
        let under_way = glances.clone();
        spawner.spawn_worker(options, move || worker.run(file, taken, &under_way))?.detach();
        Ok(Self { tasks, waiting: VecDeque::new(), due, glances, told, known: vec![], is_over: false })
    }

    /// One without a thread, and what it was asked to do since the last look.
    #[cfg(test)]
    pub(crate) fn detached() -> (Self, impl FnMut() -> Vec<String>) {
        let ((tasks, taken), told) = (sync_channel(8), channel().1);
        let people = Self { tasks, waiting: VecDeque::new(), due: Arc::default(), glances: Arc::default(), told, known: vec![], is_over: true };
        (people, move || taken.try_iter().map(|task| match task {
            Task::Prepare => "prepare".into(),
            Task::Meet { id, .. } => format!("meet {id}"),
            Task::Enroll(name, _) => format!("enroll {name}"),
            Task::Forget(name) => format!("forget {name}"),
            Task::Watch(_) => "watch".into(),
        }).collect())
    }

    fn give(&mut self, task: Task) {
        self.due.fetch_add(1, Ordering::AcqRel);
        self.waiting.push_back(task);
        self.hand_over();
    }

    fn hand_over(&mut self) {
        while let Some(task) = self.waiting.pop_front() {
            match self.tasks.try_send(task) {
                Ok(()) => {}
                Err(TrySendError::Full(task)) => return self.waiting.push_front(task),
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }

    /// Reads the networks now, so that the first meeting is as quick as the others.
    pub fn prepare(&mut self) {
        self.give(Task::Prepare);
    }

    /// Asks who is in the picture and speaks in the clip, 16 kHz mono; either may be missing.
    pub fn meet(&mut self, id: u64, picture: Option<Arc<StampedFrame>>, clip: Vec<f32>) {
        self.give(Task::Meet { id, picture, clip });
    }

    /// Remembers someone by that name.
    pub fn enroll(&mut self, name: &str, traits: Traits) {
        self.give(Task::Enroll(name.into(), traits));
    }

    /// Looks who is in the picture when nobody asked. Left out while there is anything else to do.
    pub fn watch(&mut self, picture: Arc<StampedFrame>) {
        if self.due.load(Ordering::Acquire) == 0 && self.glances.swap(1, Ordering::AcqRel) == 0 && self.tasks.try_send(Task::Watch(picture)).is_err() {
            self.glances.store(0, Ordering::Release);
        }
    }

    pub fn forget(&mut self, name: &str) {
        self.give(Task::Forget(name.into()));
    }

    pub fn known(&self) -> &[Known] {
        &self.known
    }

    /// Takes what has come. Call it every frame.
    pub fn poll(&mut self, out: &mut Vec<PeopleEvent>) {
        self.hand_over();
        loop {
            match self.told.try_recv() {
                Ok(Told::Event(event)) => out.push(event),
                Ok(Told::Known(known)) => {
                    self.known = known;
                    out.push(PeopleEvent::Changed);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    if !std::mem::replace(&mut self.is_over, true) {
                        out.push(PeopleEvent::Trouble("The duck cannot tell people apart any more: that part of it has stopped.".into()));
                    }
                    return;
                }
            }
        }
    }
}

/// A network that is read at its first use, once.
enum Net<T> {
    Unread,
    Ready(T),
    Missing,
}

impl<T> Net<T> {
    fn get(&mut self, read: impl FnOnce() -> Result<T, String>, trouble: impl FnOnce(String)) -> Option<&mut T> {
        if let Self::Unread = self {
            *self = match read() {
                Ok(net) => Self::Ready(net),
                Err(why) => {
                    trouble(why);
                    Self::Missing
                }
            };
        }
        if let Self::Ready(net) = self { Some(net) } else { None }
    }
}

/// The thread's side.
struct Work {
    due: Arc<AtomicUsize>,
    tell: Sender<Told>,
    wake: WakeHook,
    finder: Net<FaceFinder>,
    faces: Net<FaceNet>,
    voices: Net<VoiceprintEmbedder>,
    weights: PathBuf,
}

/// A face's place in pixels.
fn in_pixels(face: &Face, picture: &StampedFrame) -> FaceBox {
    let ([x0, y0, x1, y1], w, h) = (face.place, picture.width as f32, picture.height as f32);
    FaceBox::new(x0 * w, y0 * h, x1 * w, y1 * h)
}

impl Work {
    fn tell(&self, told: Told) {
        // Without a screen there is nobody to tell.
        let _ = self.tell.send(told);
        (self.wake)();
    }

    fn run(mut self, file: PathBuf, tasks: Receiver<Task>, glances: &AtomicUsize) {
        let (mut memory, trouble) = Memory::open(file);
        trouble.into_iter().for_each(|why| self.tell(Told::Event(PeopleEvent::Trouble(why))));
        if !memory.known().is_empty() {
            self.tell(Told::Known(memory.known()));
        }
        while let Ok(task) = tasks.recv() {
            if let Task::Watch(picture) = task {
                // It is over before it is told: whoever hears of it may send the next.
                let seen = self.watch(&picture, &memory);
                glances.store(0, Ordering::Release);
                if let Some(faces) = seen {
                    self.tell(Told::Event(PeopleEvent::Faces(faces)));
                }
                continue;
            }
            self.work(task, &mut memory);
            self.due.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn work(&mut self, task: Task, memory: &mut Memory) {
        match task {
            Task::Prepare => {
                self.finder();
                self.faces();
                self.voices();
            }
            Task::Meet { id, picture, clip } => self.meet(id, picture, &clip, memory),
            Task::Enroll(name, traits) => {
                let (has_face, has_voice) = (traits.face.is_some(), traits.voice.is_some());
                let done = memory.enroll(&name, &traits);
                if done.is_ok() {
                    self.tell(Told::Known(memory.known()));
                }
                let (name, result) = match done {
                    Ok(name) => (name, Ok(())),
                    Err(why) => (name, Err(why)),
                };
                self.tell(Told::Event(PeopleEvent::Enrolled { name, has_face, has_voice, result }));
            }
            Task::Forget(name) => match memory.forget(&name) {
                Ok(true) => self.tell(Told::Known(memory.known())),
                Ok(false) => {}
                Err(why) => self.tell(Told::Event(PeopleEvent::Trouble(format!("{name} is not forgotten: {why}")))),
            },
            Task::Watch(_) => {}
        }
    }

    fn meet(&mut self, id: u64, picture: Option<Arc<StampedFrame>>, clip: &[f32], memory: &mut Memory) {
        let found = picture.as_ref().and_then(|picture| self.find(picture, || false)).unwrap_or_default();
        // Whoever talks to the duck is the one nearest to it.
        let nearest = found.iter().max_by(|a, b| a.size().total_cmp(&b.size()));
        let face = nearest.zip(picture.as_ref()).and_then(|(face, picture)| self.face(picture, face));
        let traits = Traits { face, voice: self.voice(clip) };
        let who = memory.who(&traits);
        let learned = who.is_some().then(|| memory.refine(&traits, found.len() == 1));
        self.tell(Told::Event(PeopleEvent::Met { id, who, traits }));
        match learned {
            Some(Ok(true)) => self.tell(Told::Known(memory.known())),
            Some(Err(why)) => self.tell(Told::Event(PeopleEvent::Trouble(format!("What was learned about someone is lost: {why}")))),
            _ => {}
        }
    }

    /// The faces and their names, or `None` as soon as there is something else to do.
    fn watch(&mut self, picture: &StampedFrame, memory: &Memory) -> Option<Vec<Seen>> {
        let due = self.due.clone();
        let is_wanted = || due.load(Ordering::Acquire) > 0;
        let found = self.find(picture, is_wanted)?;
        let mut out = Vec::with_capacity(found.len());
        for (i, face) in found.iter().enumerate() {
            if is_wanted() {
                return None;
            }
            // With nobody known there is nobody to compare with.
            let traits = (i < GLANCES && !memory.known().is_empty()).then(|| self.face(picture, face)).flatten();
            out.push(Seen { place: face.place, name: traits.and_then(|face| memory.name_of(&face).map(Into::into)) });
        }
        Some(out)
    }

    fn finder(&mut self) -> Option<&mut FaceFinder> {
        let (file, tell, wake) = (self.weights.join(FINDER), &self.tell, &self.wake);
        self.finder.get(|| std::fs::read(file).map_err(|e| e.to_string()).and_then(|file| FaceFinder::read(&file)), |why| report(tell, wake, "It cannot find faces", &why))
    }

    fn faces(&mut self) -> Option<&mut FaceNet> {
        let (file, tell, wake) = (self.weights.join(FACES), &self.tell, &self.wake);
        self.faces.get(|| FaceNet::load(file).map_err(|e| e.to_string()), |why| report(tell, wake, "It cannot tell faces apart", &why))
    }

    fn voices(&mut self) -> Option<&mut VoiceprintEmbedder> {
        let (folder, tell, wake) = (self.weights.join(VOICES), &self.tell, &self.wake);
        self.voices.get(|| VoiceprintEmbedder::load(&folder), |why| report(tell, wake, "It cannot tell voices apart", &why))
    }

    fn find(&mut self, picture: &StampedFrame, must_end: impl Fn() -> bool) -> Option<Vec<Face>> {
        self.finder()?.find(&picture.rgb, picture.width, picture.height, must_end)
    }

    /// `None` also for a face too small to know anyone by.
    fn face(&mut self, picture: &StampedFrame, face: &Face) -> Option<Box<FaceEmbedding>> {
        let place = in_pixels(face, picture);
        place.check(picture.width, picture.height).ok()?;
        self.faces()?.embed_face(&picture.rgb, picture.width, picture.height, place).ok().map(Box::new)
    }

    /// `None` also for a clip in which nobody speaks. Of a long one the end counts.
    fn voice(&mut self, clip: &[f32]) -> Option<Box<Voiceprint>> {
        if clip.len() < VOICEPRINT_MIN_SAMPLES {
            return None;
        }
        self.voices()?.embed(&clip[clip.len().saturating_sub(VOICEPRINT_MAX_SAMPLES)..]).ok().map(Box::new)
    }
}

fn report(tell: &Sender<Told>, wake: &WakeHook, what: &str, why: &str) {
    let _ = tell.send(Told::Event(PeopleEvent::Trouble(format!("{what}: {why}"))));
    wake();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;
    use detector::tests::drawn;
    use memory::tests::Folder;

    fn picture(at: [f32; 3]) -> Arc<StampedFrame> {
        Arc::new(StampedFrame { seq: 7, width: 640, height: 480, rgb: drawn(640, 480, at), ..Default::default() })
    }

    fn trait_of<const N: usize>(who: usize) -> Option<Box<[f32; N]>> {
        let mut out = Box::new([0.; N]);
        out[who] = 1.;
        Some(out)
    }

    /// A thread's side whose networks are where `weights` says, and what it tells.
    fn work(weights: PathBuf) -> (Work, Receiver<Told>) {
        let (tell, told) = channel();
        (Work { due: Arc::default(), tell, wake: Arc::new(|| {}), finder: Net::Unread, faces: Net::Unread, voices: Net::Unread, weights }, told)
    }

    #[test]
    fn without_the_networks_it_says_so_once_and_goes_on() {
        let folder = Folder::new("missing");
        let ((mut work, told), (mut memory, _)) = (work(folder.0.clone()), Memory::open(folder.file()));
        for id in 0..3 {
            work.work(Task::Meet { id, picture: Some(picture([320., 200., 200.])), clip: vec![0.1; 16_000] }, &mut memory);
        }
        work.work(Task::Prepare, &mut memory);
        let told: Vec<_> = told.try_iter().collect();
        assert_eq!(told.iter().filter(|told| matches!(told, Told::Event(PeopleEvent::Trouble(_)))).count(), 3, "once for each network");
        assert_eq!(told.iter().filter(|told| matches!(told, Told::Event(PeopleEvent::Met { who: None, traits: Traits { face: None, voice: None }, .. }))).count(), 3);
    }

    #[test]
    fn the_screen_enrolls_and_forgets_without_waiting() {
        let folder = Folder::new("screen");
        let ((tasks, taken), (tell, told)) = (sync_channel(1), channel());
        let mut people = People { tasks, waiting: VecDeque::new(), due: Arc::default(), glances: Arc::default(), told, known: vec![], is_over: false };
        let (mut work, _) = work(folder.0.clone());
        (work.due, work.tell) = (people.due.clone(), tell);
        for (who, name) in ["Alice", "Bob"].into_iter().enumerate() {
            people.enroll(name, Traits { face: trait_of(who), voice: trait_of(who) });
        }
        people.enroll("Alice", Traits::default());
        people.forget("bob");
        assert_eq!(people.waiting.len(), 3, "no room yet, and nothing is lost");
        people.watch(Arc::default());
        assert_eq!(people.glances.load(Ordering::Relaxed), 0, "no glance while there is something to do");
        let mut memory = Memory::open(folder.file()).0;
        let mut events = vec![];
        for _ in 0..4 {
            work.work(taken.try_recv().unwrap(), &mut memory);
            work.due.fetch_sub(1, Ordering::AcqRel);
            people.poll(&mut events);
        }
        assert_eq!(people.known(), [Known { name: "Alice".into(), faces: 1, voices: 1 }]);
        let enrolled: Vec<_> = events.iter().filter_map(|event| if let PeopleEvent::Enrolled { name, has_face, result, .. } = event { Some((&name[..], *has_face, result.is_ok())) } else { None }).collect();
        assert_eq!(enrolled, [("Alice", true, true), ("Bob", true, true), ("Alice", false, false)]);
        assert_eq!(measured(|| people.poll(&mut events)), 0);
        for _ in 0..2 {
            people.watch(Arc::default());
        }
        assert!(matches!(taken.try_recv(), Ok(Task::Watch(_))) && taken.try_recv().is_err(), "one glance at a time");
        // The thread has ended: it is told once.
        drop((work, taken));
        events.clear();
        (0..3).for_each(|_| people.poll(&mut events));
        assert!(matches!(events[..], [PeopleEvent::Trouble(_)]));
        people.meet(1, None, vec![]);
    }

    #[test]
    fn a_glance_ends_as_soon_as_someone_is_to_be_met() {
        let folder = Folder::new("glance");
        let ((mut work, _told), (memory, _)) = (work(weights()), Memory::open(folder.file()));
        if !work.weights.join(FINDER).is_file() {
            return;
        }
        let seen = work.watch(&picture([320., 200., 200.]), &memory).unwrap();
        assert!(matches!(&seen[..], [Seen { name: None, .. }]), "{seen:?}");
        work.due.store(1, Ordering::Release);
        assert_eq!(work.watch(&picture([320., 200., 200.]), &memory), None);
    }
}
