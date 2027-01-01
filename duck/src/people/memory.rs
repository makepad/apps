//! The people the duck knows: a few views of each one's face and a few samples of their voice, in one
//! private file. No picture and no sound is kept, and what is kept is in no log and no message.
use super::{Known, Traits, Whom};
use makepad_ai_speech::voiceprint::{Voiceprint, VoiceprintConfig, VoiceprintGallery, VOICEPRINT_DIM};
use makepad_ai_vision::face_memory::{DEFAULT_THRESHOLD, MIN_MARGIN};
use makepad_ai_vision::facenet::{similarity, unit, FaceEmbedding, FACENET_EMBEDDING, FACENET_MODEL_ID};
use makepad_strict_json::{self as json, Value};
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Views of a face, and samples of a voice, kept of one person.
const MOST_KEPT: usize = 5;
const MOST_NAME: usize = 64;
const VERSION: i64 = 1;
const VOICE_MODEL_ID: &str = "wespeaker-resnet34-lm";
/// How alike a face or a voice must be before it is learned from, or taken as proof that this is someone.
const SURE: f32 = 0.8;
/// One more alike than this teaches nothing new.
const SAME: f32 = 0.97;
/// How far below its threshold each may stay when both say the same name.
const TOGETHER: f32 = 0.08;
/// How much surer one must be than the other when they say different names, as a share of the way from
/// the threshold to certainty.
const LEAD: f32 = 0.35;

#[derive(Clone)]
struct Person {
    name: String,
    /// The oldest first; that one always stays: it is what the person themselves showed.
    faces: Vec<Box<FaceEmbedding>>,
    voices: Vec<Box<Voiceprint>>,
}

fn unit_voice(voice: &Voiceprint) -> Option<Voiceprint> {
    let length = voice.iter().map(|v| v * v).sum::<f32>().sqrt();
    (length.is_finite() && length > 1e-6).then(|| voice.map(|v| v / length))
}

fn dot<const N: usize>(a: &[f32; N], b: &[f32; N]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Adds one, and drops of the two most alike the older, but never the first.
fn keep<const N: usize>(all: &mut Vec<Box<[f32; N]>>, new: [f32; N]) {
    all.push(Box::new(new));
    if all.len() > MOST_KEPT {
        let pairs = (0..all.len()).flat_map(|a| (a + 1..all.len()).map(move |b| (a, b)));
        let closest = pairs.map(|(a, b)| (dot(&all[a], &all[b]), a, b)).max_by(|a, b| a.0.total_cmp(&b.0));
        let (a, b) = closest.map_or((1, 1), |(_, a, b)| (a, b));
        all.remove(if a == 0 { b } else { a });
    }
}

fn is_name_of(person: &Person, name: &str) -> bool {
    person.name.to_lowercase() == name.to_lowercase()
}

/// The name as it is shown, if it can be one.
pub fn clean_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    if name.is_empty() || name.chars().count() > MOST_NAME || name.chars().any(hidden) {
        return Err(format!("a name has 1 to {MOST_NAME} letters"));
    }
    Ok(name)
}

/// One sense's best guess.
#[derive(Clone, Copy)]
struct Guess {
    person: usize,
    score: f32,
    /// Over the next best person.
    lead: f32,
    threshold: f32,
    least_lead: f32,
}

impl Guess {
    fn is_known(&self) -> bool {
        self.score >= self.threshold && self.lead >= self.least_lead && self.lead > 0.
    }

    fn is_near(&self) -> bool {
        self.score >= self.threshold - TOGETHER && self.lead >= self.least_lead && self.lead > 0.
    }

    fn sureness(&self) -> f32 {
        (self.score - self.threshold) / (1. - self.threshold)
    }
}

/// Who it is, and which senses say so.
fn judge(face: Option<Guess>, voice: Option<Guess>) -> Option<(usize, [bool; 2])> {
    if let (Some(face), Some(voice)) = (face, voice) {
        if face.person == voice.person && face.is_near() && voice.is_near() {
            return Some((face.person, [true, true]));
        }
    }
    match (face.filter(Guess::is_known), voice.filter(Guess::is_known)) {
        // The same person was taken care of above.
        (Some(face), Some(voice)) => match face.sureness() - voice.sureness() {
            by if by >= LEAD => Some((face.person, [true, false])),
            by if by <= -LEAD => Some((voice.person, [false, true])),
            _ => None,
        },
        (Some(face), None) => Some((face.person, [true, false])),
        (None, Some(voice)) => Some((voice.person, [false, true])),
        (None, None) => None,
    }
}

pub struct Memory {
    file: PathBuf,
    people: Vec<Person>,
    voices: VoiceprintGallery,
    /// Why nothing may be written: what is there could not be read, and is not to be lost.
    is_sealed: Option<String>,
}

fn gallery(people: &[Person]) -> VoiceprintGallery {
    let config = VoiceprintConfig { max_samples: MOST_KEPT, ..VoiceprintConfig::default() };
    let mut out = VoiceprintGallery::new(config).unwrap_or_default();
    for person in people {
        // All were looked at when they came in.
        person.voices.iter().for_each(|voice| _ = out.enroll(&person.name, voice));
    }
    out
}

impl Memory {
    /// Reads the file, or begins with nobody when there is none. What is not right with it comes along; a
    /// damaged file is put aside.
    pub fn open(file: PathBuf) -> (Self, Option<String>) {
        let mut out = Self { file, people: vec![], voices: gallery(&[]), is_sealed: None };
        let why = match read(&out.file) {
            Ok(None) => return (out, None),
            Err(e) => format!("The people the duck knows cannot be read: {e}"),
            Ok(Some(bytes)) => match parse(&bytes) {
                Ok(people) => {
                    (out.voices, out.people) = (gallery(&people), people);
                    return (out, None);
                }
                Err(why) => match put_aside(&out.file) {
                    Ok(aside) => return (out, Some(format!("The file of the people the duck knows is damaged ({why}). It was kept as {aside}."))),
                    Err(e) => format!("The file of the people the duck knows is damaged ({why}), and cannot be put aside: {e}"),
                },
            },
        };
        out.is_sealed = Some(why.clone());
        (out, Some(why))
    }

    pub fn known(&self) -> Vec<Known> {
        self.people.iter().map(|person| Known { name: person.name.clone(), faces: person.faces.len(), voices: person.voices.len() }).collect()
    }

    fn guess_face(&self, face: &FaceEmbedding) -> Option<Guess> {
        let face = unit(face)?;
        let (mut best, mut second) = (None::<(usize, f32)>, 0f32);
        for (i, person) in self.people.iter().enumerate().filter(|(_, person)| !person.faces.is_empty()) {
            let score = person.faces.iter().map(|view| similarity(view, &face)).fold(-1., f32::max);
            match best {
                Some((_, top)) if score <= top => second = second.max(score),
                _ => {
                    second = best.map_or(second, |(_, top)| second.max(top));
                    best = Some((i, score));
                }
            }
        }
        best.map(|(person, score)| Guess { person, score, lead: score - second, threshold: DEFAULT_THRESHOLD, least_lead: MIN_MARGIN })
    }

    fn guess_voice(&self, voice: &Voiceprint) -> Option<Guess> {
        let VoiceprintConfig { threshold, min_margin, .. } = VoiceprintConfig::default();
        let found = self.voices.identify(voice)?;
        let person = self.people.iter().position(|person| is_name_of(person, found.name))?;
        Some(Guess { person, score: found.best_score, lead: found.margin, threshold, least_lead: min_margin })
    }

    /// Who has that face, that voice, or both.
    pub fn who(&self, traits: &Traits) -> Option<Whom> {
        let (person, [by_face, by_voice]) = judge(traits.face.as_ref().and_then(|face| self.guess_face(face)), traits.voice.as_ref().and_then(|voice| self.guess_voice(voice)))?;
        Some(Whom { name: self.people[person].name.clone(), by_face, by_voice })
    }

    /// The name that goes with a face alone.
    pub fn name_of(&self, face: &FaceEmbedding) -> Option<&str> {
        self.guess_face(face).filter(Guess::is_known).map(|guess| &self.people[guess.person].name[..])
    }

    /// Learns a little more about whoever this surely is; `alone`: no other face was there. Returns whether
    /// there was anything to learn.
    pub fn refine(&mut self, traits: &Traits, alone: bool) -> Result<bool, String> {
        let (face, voice) = (traits.face.as_ref().and_then(|face| self.guess_face(face)), traits.voice.as_ref().and_then(|voice| self.guess_voice(voice)));
        let Some((at, _)) = judge(face, voice) else { return Ok(false) };
        let sure = |guess: Option<Guess>| guess.is_some_and(|guess| guess.person == at && guess.is_known() && guess.score >= SURE);
        // The other sense speaks of another person, or might.
        let doubts = |guess: Option<Guess>| guess.is_some_and(|guess| guess.person != at && guess.score >= guess.threshold - TOGETHER);
        if doubts(face) || doubts(voice) || !(sure(face) || sure(voice)) {
            return Ok(false);
        }
        let mut people = self.people.clone();
        let person = &mut people[at];
        let mut learns = false;
        let is_new = |guess: Option<Guess>| sure(guess) && guess.is_some_and(|guess| guess.score < SAME);
        if let Some(view) = traits.face.as_ref().and_then(|face| unit(face)) {
            if is_new(face) || person.faces.is_empty() && alone && sure(voice) {
                keep(&mut person.faces, view);
                learns = true;
            }
        }
        if let Some(sample) = traits.voice.as_ref().and_then(|voice| unit_voice(voice)) {
            if is_new(voice) || person.voices.is_empty() && alone && sure(face) {
                keep(&mut person.voices, sample);
                learns = true;
            }
        }
        if learns {
            self.commit(people)?;
        }
        Ok(learns)
    }

    /// Someone says who they are. They are added, or known better from now on.
    pub fn enroll(&mut self, name: &str, traits: &Traits) -> Result<String, String> {
        let name = clean_name(name)?;
        let (face, voice) = (traits.face.as_ref().and_then(|face| unit(face)), traits.voice.as_ref().and_then(|voice| unit_voice(voice)));
        if face.is_none() && voice.is_none() {
            return Err("there is neither a face nor a voice to remember".into());
        }
        // One face under two names would be neither from then on.
        let guesses = [traits.face.as_ref().and_then(|face| self.guess_face(face)), traits.voice.as_ref().and_then(|voice| self.guess_voice(voice))];
        let other = guesses.into_iter().flatten().find(|guess| guess.is_known() && guess.score >= SURE && !is_name_of(&self.people[guess.person], &name));
        if let Some(other) = other {
            return Err(format!("this is {} already", self.people[other.person].name));
        }
        let mut people = self.people.clone();
        let at = people.iter().position(|person| is_name_of(person, &name)).unwrap_or_else(|| {
            people.push(Person { name: name.clone(), faces: vec![], voices: vec![] });
            people.len() - 1
        });
        let person = &mut people[at];
        face.into_iter().for_each(|face| keep(&mut person.faces, face));
        voice.into_iter().for_each(|voice| keep(&mut person.voices, voice));
        let name = person.name.clone();
        self.commit(people)?;
        Ok(name)
    }

    /// Whether there was such a person.
    pub fn forget(&mut self, name: &str) -> Result<bool, String> {
        let mut people = self.people.clone();
        people.retain(|person| !is_name_of(person, name.trim()));
        let was_known = people.len() < self.people.len();
        if was_known {
            self.commit(people)?;
        }
        Ok(was_known)
    }

    /// The file changes first: what cannot be written is not known either.
    fn commit(&mut self, people: Vec<Person>) -> Result<(), String> {
        if let Some(why) = &self.is_sealed {
            return Err(why.clone());
        }
        replace(&self.file, write(&people).as_bytes()).map_err(|e| format!("it cannot be written down: {e}"))?;
        (self.voices, self.people) = (gallery(&people), people);
        Ok(())
    }
}

fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let values = value.as_arr().filter(|values| values.len() == N)?;
    let mut out = [0.; N];
    for (out, value) in out.iter_mut().zip(values) {
        *out = match value {
            Value::F64(v) => *v as f32,
            Value::Int(v) => *v as f32,
            _ => return None,
        };
    }
    Some(out)
}

fn templates<const N: usize>(person: &Value, field: &str, unit: impl Fn(&[f32; N]) -> Option<[f32; N]>) -> Result<Vec<Box<[f32; N]>>, String> {
    let all = person.get(field).and_then(Value::as_arr).filter(|all| all.len() <= MOST_KEPT).ok_or_else(|| format!("no right {field}"))?;
    all.iter().map(|one| numbers(one).and_then(|one| unit(&one)).map(Box::new)).collect::<Option<_>>().ok_or_else(|| format!("broken {field}"))
}

fn parse(bytes: &[u8]) -> Result<Vec<Person>, String> {
    let file = json::parse(bytes)?;
    let says = |field: &str| file.get(field).and_then(Value::as_str);
    if file.get("version").and_then(Value::as_i64) != Some(VERSION) || says("face_model") != Some(FACENET_MODEL_ID) || says("voice_model") != Some(VOICE_MODEL_ID) {
        return Err("it is of another version".into());
    }
    let mut out: Vec<Person> = vec![];
    for person in file.get("people").and_then(Value::as_arr).ok_or("there are no people in it")? {
        let name = clean_name(person.get("name").and_then(Value::as_str).unwrap_or_default())?;
        if out.iter().any(|person| is_name_of(person, &name)) {
            return Err("someone is in it twice".into());
        }
        out.push(Person { name, faces: templates::<FACENET_EMBEDDING>(person, "faces", unit)?, voices: templates::<VOICEPRINT_DIM>(person, "voices", unit_voice)? });
    }
    Ok(out)
}

fn write(people: &[Person]) -> String {
    fn all<const N: usize>(of: &[Box<[f32; N]>]) -> Value {
        Value::Arr(of.iter().map(|one| Value::Arr(one.iter().map(|v| Value::F64(f64::from(*v))).collect())).collect())
    }
    let people = people.iter().map(|person| json::obj(vec![("name", json::s(&person.name[..])), ("faces", all(&person.faces)), ("voices", all(&person.voices))]));
    json::obj(vec![("version", Value::Int(VERSION)), ("face_model", json::s(FACENET_MODEL_ID)), ("voice_model", json::s(VOICE_MODEL_ID)), ("people", Value::Arr(people.collect()))]).to_json()
}

/// What is there itself; a link is not followed.
fn read(file: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(file) {
        Ok(found) if found.is_file() => {}
        Ok(_) => return Err(Error::new(ErrorKind::InvalidInput, "it is no regular file")),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    only_mine(file, 0o600)?;
    fs::read(file).map(Some)
}

fn only_mine(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// Moves a damaged file out of the way, to a name nothing has yet.
fn put_aside(file: &Path) -> std::io::Result<String> {
    for n in 1..1000 {
        let name = format!("people.damaged-{n}.json");
        let aside = file.with_file_name(&name);
        if fs::symlink_metadata(&aside).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            fs::rename(file, aside)?;
            return Ok(name);
        }
    }
    Err(Error::other("there are too many of them"))
}

/// Puts `bytes` in the file's place in one step. Nobody else can read them at any time.
fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = file.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput, "no folder"))?;
    fs::create_dir_all(folder)?;
    only_mine(folder, 0o700)?;
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    // One left by a crash.
    let _ = fs::remove_file(&temp);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&temp)?;
    let written = out.write_all(bytes).and_then(|()| out.sync_all());
    drop(out);
    let done = written.and_then(|()| fs::rename(&temp, file));
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder of its own that goes with it.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("duck-people-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }

        pub fn file(&self) -> PathBuf {
            self.0.join("duck").join("people.json")
        }

        fn open(&self) -> Memory {
            let (memory, trouble) = Memory::open(self.file());
            assert_eq!(trouble, None);
            memory
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// As alike as `cos` to whoever has the number `who`, and for the rest like nobody else.
    fn like<const N: usize>(who: usize, cos: f32, rest: usize) -> Option<Box<[f32; N]>> {
        let mut out = Box::new([0.; N]);
        (out[who], out[100 + rest]) = (cos, (1. - cos * cos).sqrt());
        Some(out)
    }

    fn both(face: Option<(usize, f32)>, voice: Option<(usize, f32)>) -> Traits {
        Traits { face: face.and_then(|(who, cos)| like(who, cos, 1)), voice: voice.and_then(|(who, cos)| like(who, cos, 2)) }
    }

    fn named(memory: &Memory, traits: &Traits) -> Option<(String, bool, bool)> {
        memory.who(traits).map(|whom| (whom.name, whom.by_face, whom.by_voice))
    }

    #[test]
    fn a_face_a_voice_or_both_together_make_a_name() {
        let folder = Folder::new("fused");
        let mut memory = folder.open();
        assert_eq!(named(&memory, &both(Some((0, 1.)), Some((0, 1.)))), None);
        memory.enroll("Alice", &both(Some((0, 1.)), Some((0, 1.)))).unwrap();
        memory.enroll("Bob", &both(Some((1, 1.)), Some((1, 1.)))).unwrap();
        let who = |face, voice| named(&memory, &both(face, voice));
        let is = |name: &str, by_face, by_voice| Some((name.to_string(), by_face, by_voice));
        assert_eq!(who(Some((0, 0.7)), None), is("Alice", true, false));
        assert_eq!(who(None, Some((1, 0.7))), is("Bob", false, true));
        assert_eq!(who(Some((0, 0.7)), Some((5, 1.))), is("Alice", true, false), "a voice that nobody has");
        assert_eq!(who(Some((0, 0.56)), Some((0, 0.55))), is("Alice", true, true), "neither would do alone");
        assert_eq!(who(Some((0, 0.56)), None), None);
        assert_eq!(who(Some((0, 0.56)), Some((1, 0.55))), None);
        // They say different names.
        assert_eq!(who(Some((0, 0.9)), Some((1, 0.88))), None);
        assert_eq!(who(Some((0, 0.95)), Some((1, 0.65))), is("Alice", true, false));
        assert_eq!(who(Some((0, 0.65)), Some((1, 0.95))), is("Bob", false, true));
        assert_eq!(who(None, None), None);
        // Two who look the same are not told apart by the face.
        let mut twins = [0.; FACENET_EMBEDDING];
        (twins[0], twins[1]) = (0.71, 0.70);
        assert_eq!(named(&memory, &Traits { face: Some(Box::new(twins)), voice: None }), None);
        assert_eq!(memory.name_of(&twins), None);
        assert_eq!(memory.name_of(&like(1, 0.9, 3).unwrap()), Some("Bob"));
        assert_eq!(named(&memory, &Traits { face: Some(Box::new([f32::NAN; FACENET_EMBEDDING])), voice: Some(Box::new([0.; VOICEPRINT_DIM])) }), None);
    }

    #[test]
    fn what_was_learned_is_there_after_a_restart_and_gone_when_forgotten() {
        let folder = Folder::new("file");
        let mut memory = folder.open();
        assert_eq!(memory.enroll("  Anna   Lena ", &both(Some((0, 1.)), None)).as_deref(), Ok("Anna Lena"));
        assert_eq!(memory.enroll("anna lena", &both(None, Some((0, 1.)))).as_deref(), Ok("Anna Lena"));
        let mut memory = folder.open();
        let known = |memory: &Memory| memory.known().into_iter().map(|known| (known.name, known.faces, known.voices)).collect::<Vec<_>>();
        assert_eq!(known(&memory), [("Anna Lena".to_string(), 1, 1)]);
        assert!(memory.who(&both(None, Some((0, 0.9)))).is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&folder.file()), mode(folder.file().parent().unwrap())), (0o600, 0o700));
        }
        assert_eq!(fs::read_dir(folder.file().parent().unwrap()).unwrap().count(), 1, "nothing else is left there");
        assert_eq!((memory.forget("nobody"), memory.forget("ANNA LENA")), (Ok(false), Ok(true)));
        assert!(!fs::read_to_string(folder.file()).unwrap().contains("Anna"));
        assert!(folder.open().known().is_empty());
        for name in ["", "  ", &"x".repeat(65), "a\u{202e}b", "a\u{7}"] {
            assert!(memory.enroll(name, &both(Some((0, 1.)), None)).is_err(), "{name:?}");
        }
        assert!(memory.enroll("Carl", &Traits::default()).is_err());
    }

    #[test]
    fn nobody_takes_the_face_of_another() {
        let folder = Folder::new("taken");
        let mut memory = folder.open();
        memory.enroll("Alice", &both(Some((0, 1.)), Some((0, 1.)))).unwrap();
        assert_eq!(memory.enroll("Bob", &both(Some((0, 0.9)), None)), Err("this is Alice already".into()));
        assert_eq!(memory.enroll("Bob", &both(None, Some((0, 0.9)))), Err("this is Alice already".into()));
        assert!(memory.enroll("Bob", &both(Some((0, 0.5)), Some((0, 0.6)))).is_ok(), "only a little alike");
    }

    #[test]
    fn it_learns_only_when_it_is_sure_and_never_more_than_it_keeps() {
        let folder = Folder::new("refine");
        let mut memory = folder.open();
        memory.enroll("Alice", &both(Some((0, 1.)), None)).unwrap();
        memory.enroll("Bob", &both(Some((1, 1.)), Some((1, 1.)))).unwrap();
        for (traits, alone, learns) in [
            (both(Some((0, 0.7)), None), true, false),
            (both(Some((0, 1.)), None), true, false),
            (both(Some((0, 0.9)), Some((1, 0.58))), true, false),
            (both(Some((5, 1.)), Some((5, 1.))), true, false),
            // Whose voice it is cannot be known with others there.
            (both(Some((0, 1.)), Some((0, 1.))), false, false),
            (both(Some((0, 1.)), Some((0, 1.))), true, true),
            (both(Some((0, 0.9)), None), true, true),
        ] {
            assert_eq!(memory.refine(&traits, alone), Ok(learns));
        }
        assert!(memory.who(&both(None, Some((0, 0.9)))).is_some_and(|whom| whom.name == "Alice"));
        for rest in 3..20 {
            memory.refine(&Traits { face: like(0, 0.9, rest), voice: None }, true).unwrap();
        }
        assert_eq!(memory.known()[0].faces, MOST_KEPT);
        assert_eq!(memory.people[0].faces[0][0], 1., "what Alice showed at first stays");
        assert_eq!(folder.open().known()[0].faces, MOST_KEPT);
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_one_that_cannot_be_read_is_left_alone() {
        let folder = Folder::new("damaged");
        folder.open().enroll("Alice", &both(Some((0, 1.)), None)).unwrap();
        let good = fs::read_to_string(folder.file()).unwrap();
        for (n, bad) in ["", "{}", &good[..good.len() - 9], &good.replace("\"version\":1", "\"version\":2"), &good.replace("Alice", "")].into_iter().enumerate() {
            fs::write(folder.file(), bad).unwrap();
            let (mut memory, trouble) = Memory::open(folder.file());
            assert!(trouble.is_some_and(|trouble| trouble.contains("damaged") && !trouble.contains("0.")), "{n}");
            assert!(memory.known().is_empty());
            assert_eq!(fs::read_to_string(folder.file().with_file_name(format!("people.damaged-{}.json", n + 1))).unwrap(), *bad);
            assert!(memory.enroll("Bob", &both(Some((1, 1.)), None)).is_ok());
        }
        fs::remove_file(folder.file()).unwrap();
        fs::create_dir(folder.file()).unwrap();
        let (mut memory, trouble) = Memory::open(folder.file());
        assert!(trouble.is_some() && memory.enroll("Bob", &both(Some((1, 1.)), None)).is_err());
        assert!(folder.file().is_dir() && memory.known().is_empty());
    }
}
