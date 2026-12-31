//! What is understood without a model: the duck's name, whoever tells theirs, and the few things that
//! must happen at once. All of it looks at one short text and takes microseconds.
use crate::companion::play_modes::Play;
use crate::home::{self, HomeOrder};

/// The duck's name, and what the small models write for it.
const NAMES: [&str; 9] = ["elvis", "alvis", "elvas", "elves", "elvish", "alvas", "elviss", "alness", "ducky"];
/// What is said before the name or an order and means nothing by itself. "Pay" is a "hey" misheard.
const GREETINGS: [&str; 12] = ["hey", "hi", "hello", "ok", "okay", "oh", "yo", "hay", "pay", "and", "so", "well"];
/// Politeness around an order.
const BEFORE: [&str; 12] = ["please", "can", "could", "would", "will", "you", "now", "just", "yes", "yeah", "lets", "then"];
const AFTER: [&str; 7] = ["please", "now", "again", "okay", "ok", "buddy", "quickly"];

pub fn is_name(word: &str) -> bool {
    NAMES.iter().any(|name| word.eq_ignore_ascii_case(name))
}

/// Whether the duck's name is among the words, for texts that are not finished yet.
pub fn names_duck(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(is_name)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// Only its name.
    Wake,
    /// Whoever speaks tells how they are called.
    Name(String),
    WhoAmI,
    Stop,
    Play(Play),
    /// To a place or a thing, as it was called. Only who knows the places can tell whether it is one.
    GoTo(String),
    Home(HomeOrder),
    /// For the large model, because it was asked for.
    BigBrain(String),
    /// For the model.
    Ask(String),
}

/// The words of a text as they were written, without punctuation. Apostrophes go: "let's" is "lets".
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’' | '-')).map(|word| word.replace(['\'', '’'], "")).filter(|word| word.chars().any(char::is_alphanumeric)).collect()
}

fn is_among(words: &[&str], word: &str) -> bool {
    words.iter().any(|of| word.eq_ignore_ascii_case(of))
}

/// The text after the duck's name where that comes first, with its greeting; else all of it, and `false`.
fn without_name(text: &str) -> (&str, bool) {
    let mut rest = text;
    // A greeting may be heard as two words: "Hey, okay, Elvis".
    for _ in 0..3 {
        let start = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
        let end = start.find(|c: char| !c.is_alphanumeric()).unwrap_or(start.len());
        let (word, after) = start.split_at(end);
        if is_name(word) {
            return (after.trim_start_matches(|c: char| !c.is_alphanumeric()), true);
        }
        if !is_among(&GREETINGS, word) {
            break;
        }
        rest = after;
    }
    (text, false)
}

/// Words that are no name, though they stand where one would.
const NO_NAMES: &[&str] = &[
    "a", "an", "the", "i", "im", "me", "my", "mine", "you", "your", "he", "she", "it", "its", "we", "they", "this", "that", "these", "those", "here", "there",
    "yes", "yeah", "yep", "no", "nope", "not", "ok", "okay", "what", "whats", "who", "whos", "where", "when", "why", "how", "which", "is", "are", "am", "was", "do", "does", "dont", "did",
    "hello", "hi", "hey", "bye", "thanks", "thank", "please", "sorry", "well", "um", "uh", "hmm", "oh", "wow",
    "nobody", "somebody", "someone", "none", "nothing", "something", "human", "person", "kid", "robot", "duck", "secret",
    "hungry", "thirsty", "tired", "bored", "sad", "happy", "fine", "good", "great", "bad", "cold", "hot", "sick", "scared", "ready", "back", "home", "late", "going", "coming", "trying", "looking", "sure", "just",
    "come", "go", "stop", "follow", "kick", "dance", "walk", "look", "play", "sing", "wait", "turn", "lights", "light", "off", "on", "in", "at", "to", "from", "with", "of", "and", "or", "but", "very",
];

/// One or two words that can be somebody's name, as it is written.
fn as_name(words: &[String]) -> Option<String> {
    let is_one = |word: &String| {
        let count = word.chars().count();
        (2..=20).contains(&count) && word.chars().all(|c| c.is_alphabetic() || c == '-') && !is_among(NO_NAMES, word) && !is_name(word)
    };
    if !(1..=2).contains(&words.len()) || !words.iter().all(is_one) {
        return None;
    }
    let capital = |word: &String| {
        let mut chars = word.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>())
    };
    Some(words.iter().filter_map(capital).collect::<Vec<_>>().join(" "))
}

/// The name in "my name is …" and its like. `awaits`: the duck has just asked for it, so also a bare name is
/// one. Without that, "I'm …" counts only where the name is written as one: "I'm hungry" is none.
fn told_name(words: &[String], awaits: bool) -> Option<String> {
    const TELLS: [&[&str]; 5] = [&["my", "name", "is"], &["my", "names"], &["name", "is"], &["call", "me"], &["you", "can", "call", "me"]];
    const IS: [&[&str]; 6] = [&["im"], &["i", "am"], &["its"], &["it", "is"], &["this", "is"], &["here", "is"]];
    let after = |start: &[&str]| words.len().checked_sub(start.len()).filter(|_| start.iter().zip(words).all(|(a, b)| b.eq_ignore_ascii_case(a))).map(|_| &words[start.len()..]);
    // Whoever is polite says more: "Alice, nice to meet you".
    let first = |rest: &[String]| as_name(rest).or_else(|| as_name(&rest[..rest.len().min(1)]).filter(|_| rest.get(1).is_some_and(|word| is_among(&["and", "nice", "please"], word))));
    if let Some(rest) = TELLS.iter().find_map(|start| after(start)) {
        return first(rest);
    }
    if let Some((at, rest)) = IS.iter().enumerate().find_map(|(at, start)| Some((at, after(start)?))) {
        let is_written = rest.first().and_then(|word| word.chars().next()).is_some_and(char::is_uppercase);
        return first(rest).filter(|_| awaits || at < 2 && is_written);
    }
    if awaits { as_name(words) } else { None }
}

/// The orders, whole: none is found inside a longer sentence, which is the model's.
fn play_of(words: &str) -> Option<Play> {
    Some(match words {
        "come" | "come here" | "come over" | "come over here" | "come to me" | "come on over" | "come closer" | "come on" | "over here" | "walk to me" | "come on over here" | "come over to me" | "go to me"
        | "come back" | "come back here" => Play::ComeOver,
        "follow" | "follow me" | "followed me" | "follow me around" | "come with me" | "walk with me" | "come along" => Play::FollowMe,
        "kick" | "kick it" | "kick the ball" | "kick ball" | "kick a ball" | "kicked the ball" | "kick that ball" | "kick the ball to me" | "play ball" | "play football" | "play soccer" => Play::KickBall,
        "dance" | "dance party" | "a dance party" | "have a dance party" | "dance for me" | "dance with me" | "do a dance" | "start dancing" | "danced" => Play::Dance,
        _ => return None,
    })
}

fn who_am_i(words: &str) -> bool {
    matches!(words, "who am i" | "do you know me" | "do you know who i am" | "do you remember me" | "whats my name" | "what is my name" | "do you know my name" | "do you recognize me" | "do you recognise me")
}

fn go_to(words: &str) -> Option<String> {
    let place = ["go to ", "walk to ", "come to ", "go over to ", "come over to ", "walk over to "].iter().find_map(|start| words.strip_prefix(start))?;
    let place = ["the ", "my ", "our ", "your "].iter().find_map(|word| place.strip_prefix(word)).unwrap_or(place);
    (!place.is_empty() && place.split(' ').count() <= 4).then(|| place.into())
}

/// The question in "ask the big brain …" and its like, as it was written.
fn big_brain(text: &str) -> Option<String> {
    const STARTS: [&str; 12] = [
        "ask the big brain", "ask your big brain", "ask big brain", "use the big brain", "use your big brain", "think deeply about", "think really hard about", "think very hard about", "think hard about", "think deeply",
        "think really hard", "think hard",
    ];
    // Bytes of the lower case text are those of the text itself: only ASCII changes.
    let lower = text.to_ascii_lowercase();
    let at = if lower.starts_with("please ") { 7 } else { 0 };
    let start = STARTS.iter().find(|start| lower[at..].strip_prefix(**start).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric)))?;
    let rest = text[at + start.len()..].trim_start_matches(|c: char| !c.is_alphanumeric());
    let rest = ["about ", "and tell me ", "to tell me "].iter().find_map(|word| rest.strip_prefix(word)).unwrap_or(rest).trim();
    (!rest.is_empty()).then(|| rest.into())
}

/// What was said, and whether it was to the duck by its name. `awaits_name`: it has just asked who is there.
pub fn understand(text: &str, awaits_name: bool) -> (Heard, bool) {
    let text = text.trim();
    let (rest, mut is_named) = without_name(text);
    let mut words = words_of(rest);
    // "Come here, Elvis!"
    while words.last().is_some_and(|word| is_name(word)) {
        words.pop();
        is_named = true;
    }
    if words.is_empty() {
        return (if is_named { Heard::Wake } else { Heard::Ask(text.into()) }, is_named);
    }
    // A stop is one wherever it stands, also with the name in the middle.
    if halt(text) == Halt::Only || is_stop_misheard(&words) {
        return (Heard::Stop, is_named);
    }
    let start = words.iter().take_while(|word| is_among(&GREETINGS, word) || is_among(&BEFORE, word)).count();
    let end = start + words[start..].iter().rposition(|word| !is_among(&AFTER, word)).map_or(0, |last| last + 1);
    let order = words[start..end].join(" ").to_lowercase();
    let heard = if let Some(play) = play_of(&order) {
        Heard::Play(play)
    } else if who_am_i(&order) {
        Heard::WhoAmI
    } else if let Some(name) = told_name(&words, awaits_name) {
        Heard::Name(name)
    } else if let Some(place) = go_to(&order) {
        Heard::GoTo(place)
    } else if let Some(order) = home::understand(&order) {
        Heard::Home(order)
    } else if let Some(question) = big_brain(rest) {
        Heard::BigBrain(question)
    } else {
        Heard::Ask(if is_named && !rest.is_empty() { rest.into() } else { text.into() })
    };
    (heard, is_named)
}

/// Small models write these for a bare "stop". To halt for nothing does no harm.
fn is_stop_misheard(words: &[String]) -> bool {
    matches!(words, [word] if is_among(&["stopped", "stops", "stob", "stark", "stopp"], word))
}

/// Whether the duck is told to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    No,
    /// It begins like that, and goes on with something for the model.
    AndMore,
    /// One of the sentences is that and nothing else: it is obeyed here, and the model does not hear it.
    Only,
}

/// Words to stop are obeyed before a model has heard them.
pub fn halt(text: &str) -> Halt {
    const STOPS: [&str; 4] = ["stop", "halt", "freeze", "wait"];
    // Whom it is said to and how, before the word; and what else may follow it.
    const BEFORE: [&str; 21] = [
        "duck", "ducky", "microduck", "micro", "hey", "hi", "oh", "ok", "okay", "no", "please", "now", "just", "can", "could", "would", "will", "you", "and", "so", "whoa",
    ];
    const AFTER: [&str; 24] = [
        "it", "that", "this", "there", "here", "right", "now", "please", "duck", "ducky", "microduck", "moving", "walking", "running", "dancing", "following", "playing",
        "kicking", "me", "everything", "immediately", "okay", "hold", "on",
    ];
    let mut out = Halt::No;
    for sentence in text.split(['.', '!', '?', ';', '\n', '…']) {
        // An apostrophe is part of its word: "don't stop" has none of these before the stop.
        let words = || sentence.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’')).filter(|word| !word.is_empty());
        let mut rest = words().skip_while(|word| is_among(&BEFORE, word) || is_name(word)).peekable();
        let Some(first) = rest.next() else { continue };
        let holds = first.eq_ignore_ascii_case("hold") && rest.peek().is_some_and(|word| word.eq_ignore_ascii_case("on"));
        if !holds && !is_among(&STOPS, first) {
            continue;
        }
        if rest.all(|word| is_among(&STOPS, word) || is_among(&AFTER, word) || is_name(word)) {
            return Halt::Only;
        }
        out = Halt::AndMore;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(text: &str) -> Heard {
        understand(text, false).0
    }

    #[test]
    fn its_name_alone_wakes_it_however_it_was_heard() {
        for text in ["Elvis", "Elvis?", "Hey Elvis!", "hey, elvis.", "Hi Elvis", "Okay, Elvis.", "Alvis", "Hey Alvis.", "Elves!", "Pay elvis", "Elvis. Elvis!", "Hey Alness."] {
            assert_eq!(understand(text, false), (Heard::Wake, true), "{text}");
            assert_eq!(understand(text, true), (Heard::Wake, true), "{text}: it is nobody's name");
        }
        assert!(names_duck("hey elvis what") && names_duck("Alvis,") && !names_duck("the twelve is") && !names_duck(""));
        assert_eq!(understand("", false), (Heard::Ask(String::new()), false));
        assert_eq!(understand("Hey you", false), (Heard::Ask("Hey you".into()), false));
    }

    #[test]
    fn whoever_tells_their_name_is_understood_and_whoever_does_not_has_none() {
        for (text, name) in [
            ("I'm Alice", "Alice"), ("Hey Elvis, I'm Alice.", "Alice"), ("My name is Bob.", "Bob"), ("Elvis, my name is bob", "Bob"), ("Hey Elvis, I am Anna Lena!", "Anna Lena"), ("Call me Jo", "Jo"),
            ("my name's Zoë", "Zoë"), ("I’m Mia, nice to meet you", "Mia"),
        ] {
            assert_eq!(heard(text), Heard::Name(name.into()), "{text}");
        }
        // The duck has just asked.
        for (text, name) in [("Alice", "Alice"), ("alice.", "Alice"), ("Anna Lena", "Anna Lena"), ("It's Bob", "Bob"), ("i'm sam", "Sam"), ("This is Tim", "Tim"), ("Jean-Luc", "Jean-Luc")] {
            assert_eq!(understand(text, true).0, Heard::Name(name.into()), "{text}");
        }
        for text in ["I'm hungry", "I'm Hungry.", "It's Monday", "This is Bob", "Alice", "I'm here", "my name is", "My name is a secret", "I am going to school"] {
            assert!(matches!(heard(text), Heard::Ask(_)), "{text}");
        }
        for text in ["what", "No.", "yes please", "the red ball", "I'm not telling", "you", "R2 D2", "I", "Can you see me right now?", "x"] {
            assert!(!matches!(understand(text, true).0, Heard::Name(_)), "{text}");
        }
        for text in ["Who am I?", "Elvis, do you know me?", "Hey Elvis, what's my name?"] {
            assert_eq!(understand(text, true).0, Heard::WhoAmI, "{text}");
        }
    }

    #[test]
    fn the_games_need_no_model_but_only_when_nothing_else_is_said() {
        for (play, texts) in [
            (Play::ComeOver, &["Hey Elvis, come here!", "Elvis come over", "Elvis, come to me please", "Come here, Elvis!", "Hey Elvis. Come here.", "elvis, can you come over here?"][..]),
            (Play::FollowMe, &["Elvis, follow me!", "Hey Elvis, followed me.", "Follow me please"]),
            (Play::KickBall, &["Elvis, kick the ball!", "Hey Elvis, could you kick the ball now?", "kick it"]),
            (Play::Dance, &["Elvis, dance!", "Hey Elvis, let's dance", "Dance party!", "Elvis, let's have a dance party"]),
        ] {
            for text in texts {
                assert_eq!(heard(text), Heard::Play(play), "{text}");
            }
        }
        for text in ["Elvis, stop!", "Stop, Elvis!", "Hey Elvis, freeze", "Elvis hold on", "Hold on!", "stop", "Elvis, stopped.", "Come here\nElvis, stop"] {
            assert_eq!(heard(text), Heard::Stop, "{text}");
        }
        assert_eq!(heard("Elvis, go to the desk!"), Heard::GoTo("desk".into()));
        assert_eq!(heard("come over to my toy box please"), Heard::GoTo("toy box".into()));
        for (text, asks) in [
            ("Elvis what is that red toy?", "what is that red toy?"), ("Hey Elvis, why do ducks dance?", "why do ducks dance?"), ("Elvis, come here and tell me a joke", "come here and tell me a joke"),
            ("Do ducks follow me?", "Do ducks follow me?"), ("Who was Elvis Presley?", "Who was Elvis Presley?"), ("Hold on tight to the rope", "Hold on tight to the rope"),
        ] {
            assert_eq!(heard(text), Heard::Ask(asks.into()), "{text}");
        }
    }

    #[test]
    fn the_big_brain_is_asked_by_its_name_with_the_question_as_it_was_said() {
        for (text, asks) in [
            ("Elvis, ask the big brain: why is the sky blue?", "why is the sky blue?"), ("Hey Elvis, think deeply about black holes", "black holes"),
            ("Think really hard, how do Magnets work?", "how do Magnets work?"), ("please ask your big brain about İstanbul", "İstanbul"),
        ] {
            assert_eq!(heard(text), Heard::BigBrain(asks.into()), "{text}");
        }
        for text in ["Ask the big brain", "Think harder about it", "I think deeply"] {
            assert!(matches!(heard(text), Heard::Ask(_)), "{text}");
        }
    }
}
