//! The big brain: a large model beyond the house, for questions that the local one is too small for. It is
//! reached through the hub, with the login that the hub has; nothing here knows a key.
//!
//! What leaves the house is one text, made by [`clean`]: the question, without who asked it. No picture,
//! no sound, no conversation and nothing of [`crate::people`] is ever at hand here.
use makepad_ai_hub::hub_chat::{ChatReach, HubChatConfig, HubChatSession};
use makepad_ai_hub::local_llm::{LocalLlmConfig, ToolSpec};
use makepad_ai_hub::speech::WakeHook;

/// When the big brain is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Asks {
    /// When the local model finds a question too hard, and when it is asked for by name.
    #[default]
    Auto,
    /// For every question. Orders stay here, where the tools are.
    Always,
    /// Never: nothing leaves the house.
    LocalOnly,
}

impl Asks {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Always, Self::LocalOnly];
}

/// Which one, as the hub names them: the model, and for the hub's Claude which Claude.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provider {
    pub name: &'static str,
    model: &'static str,
    claude: Option<&'static str>,
}

pub const PROVIDERS: [Provider; 2] = [
    Provider { name: "Claude", model: makepad_ai_hub::claude_cli::MODEL_ID, claude: Some("claude-opus-5-6") },
    Provider { name: "Codex", model: makepad_ai_hub::codex_hub::MODEL_ID, claude: None },
];

const PROMPT: &str = "You are the deep thoughts of Elvis, a cheerful, curious little robot duck who is talking with a child. \
Answer the question truthfully and vividly in two to four short, lively sentences of simple words, with one surprising fact or a fun comparison. \
Your answer is read aloud as it is: plain spoken text only, no markdown, no lists, no asterisks, no headings, no code, no emoji, no links. \
Be kind and never scary. When something is dangerous or somebody is hurt or sad, say so gently and tell them to fetch a grown-up. Do not ask for names or anything private.";

/// The longest question, in characters: a minute of talking.
const LONGEST: usize = 1200;

/// How long the big brain may be silent before the local one answers, s.
pub const PATIENCE: f64 = 25.;

pub const TOOL: &str = "ask_frontier";

pub fn spec() -> ToolSpec {
    ToolSpec::new(TOOL, "Hands a hard question to a much larger model beyond this house, which answers the child itself, aloud. For deep or tricky questions of science, history, how things work, or anything you are not sure of. Not for orders, for what you see, or for chatting. Say nothing after it.",
        r#"{"type":"object","properties":{"question":{"type":"string","description":"the whole question by itself, without names or anything private"}},"required":["question"],"additionalProperties":false}"#)
}

/// The most digits that a run of them may have: a year or a distance passes, a telephone number does not.
const MOST_DIGITS: usize = 6;

fn has_too_many_digits(text: &str) -> bool {
    text.chars().filter(|c| c.is_numeric()).count() > MOST_DIGITS
}

/// Whether the text has four numbers up to 255 with dots between them.
fn has_dotted_quad(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_digit() && c != '.').any(|run| {
        let parts: Vec<_> = run.split('.').filter(|part| !part.is_empty()).collect();
        parts.len() == 4 && parts.iter().all(|part| part.parse::<u8>().is_ok())
    })
}

/// Puts "something" in the place of every number that somebody could be reached or found by, however it is
/// broken into groups: whatever is no letter may stand between the digits of one number.
fn without_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(from) = rest.find(char::is_numeric) {
        let run = &rest[from..];
        // It ends with its last digit; what joined it to nothing more stays. A Roman numeral's sign is a letter, too:
        // here it is a digit, so that a run has at least the one it began with.
        let reach = run.find(|c: char| c.is_alphabetic() && !c.is_numeric()).unwrap_or(run.len());
        let end = run[..reach].char_indices().rfind(|(_, c)| c.is_numeric()).map_or(reach, |(at, c)| at + c.len_utf8());
        out.push_str(&rest[..from]);
        let number = &run[..end];
        if has_too_many_digits(number) || has_dotted_quad(number) { out.push_str(" something ") } else { out.push_str(number) }
        rest = &run[end..];
    }
    out + rest
}

/// The question as it may leave the house: nobody's name, no address, no number that somebody could be reached
/// or found by. `names` are those the duck knows.
pub fn clean<'a>(question: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    // "Anna-Lena" is Anna Lena, "Mia/Noah" are two, and "Alice's" still names Alice.
    let between = |c: char| !c.is_alphanumeric();
    let parts: Vec<String> = names.into_iter().flat_map(|name| name.split(between)).filter(|part| part.chars().count() > 1).map(str::to_lowercase).collect();
    let is_named = |word: &str| word.split(between).map(str::to_lowercase).any(|core| parts.contains(&core));
    let is_address = |word: &str| word.contains('@') || word.contains("://") || word.to_ascii_lowercase().starts_with("www.");
    // Addresses go first, whole: their digits are no number of their own.
    let words = question.split(|c: char| c.is_whitespace() || c.is_control()).map(|word| if is_address(word) { "something" } else { word });
    let question = without_numbers(&words.collect::<Vec<_>>().join(" "));
    let mut out = String::new();
    for word in question.split_whitespace() {
        let word = if is_named(word) {
            // Two parts of one name are one friend.
            if out.ends_with("a friend") { continue }
            "a friend"
        } else if has_too_many_digits(word) {
            // Letters between them, as in the number of a bank account.
            "something"
        } else {
            word
        };
        if out.chars().count() + word.chars().count() >= LONGEST {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Whether a text asks something, and does not only tell or order.
pub fn is_question(text: &str) -> bool {
    const ASKS: [&str; 24] = [
        "what", "whats", "why", "how", "who", "whos", "when", "where", "which", "is", "are", "does", "do", "did", "can", "could", "was", "were", "will", "would", "explain", "tell", "have", "has",
    ];
    // What it is about the duck itself or this room is the local model's, which sees and acts.
    const HERE: [&str; 13] = ["you", "your", "here", "this", "that", "me", "my", "see", "room", "come", "walk", "dance", "look"];
    let mut words = text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’')).filter(|word| !word.is_empty()).map(|word| word.to_lowercase().replace(['\'', '’'], ""));
    let Some(first) = words.next() else { return false };
    let is_here = words.any(|word| HERE.contains(&word.as_str()));
    (text.trim_end().ends_with('?') || ASKS.contains(&first.as_str())) && (!is_here || first == "explain" || first == "tell")
}

/// One question to it, in a session of its own: only what [`clean`] made goes in, and nothing that was asked
/// before goes along.
pub fn start(provider: Provider, wake: WakeHook) -> HubChatSession {
    HubChatSession::start(HubChatConfig {
        reach: ChatReach::Lan,
        llm: LocalLlmConfig::new(Default::default()),
        preferred_model: Some(provider.model.into()),
        max_tokens: Some(400),
        thinking: None,
        claude_model: provider.claude.map(Into::into),
        system_prompt: PROMPT.into(),
        tools: Vec::new(),
        wake: Some(wake),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_can_be_known_by_what_leaves_the_house() {
        let names = ["Alice", "Anna Lena", "Jo"];
        for (question, cleaned) in [
            ("Why is the sky blue?", "Why is the sky blue?"),
            ("Alice wants to know: why is Alice's cat so fluffy?", "a friend wants to know: why is a friend cat so fluffy?"),
            ("Is Anna Lena taller than jo?", "Is a friend taller than a friend"),
            ("Write to kid@example.org or call 555 0100200 about whales", "Write to something or call something about whales"),
            ("Call 555 010 0200 or 06 12 34 56 78, or (555) 010-0200!", "Call something or something , or ( something !"),
            ("Is 192.0.2.7 near http://192.0.2.7:80/x?", "Is something near something"),
            ("Anna-Lena's dog and Lena\u{2013}Anna", "a friend dog and a friend"),
            ("Was it hot in 1914, and 1 2 3 years later?", "Was it hot in 1914, and 1 2 3 years later?"),
            ("Are Alice/Jo, \"Anna\", jo_lena and (Alice)\u{b7}x friends?", "Are a friend and a friend friends?"),
            ("Who is Alice\u{b7}Jo or Lena.Anna or jo's", "Who is a friend or a friend or a friend"),
            ("Call 555\u{b7}010\u{b7}0200 or 555/010/0200 or 555.010.0200 or 555\u{2011}010\u{2011}0200 now", "Call something or something or something or something now"),
            ("Call 555 \u{2022} 010 | 0200 or 555*010#0200 or \"555\" '010' ~0200 now", "Call something or something or \" something now"),
            ("Is AB12CD34EF56GH7 mine, and is R2D2 or a 747-400 yours?", "Is something mine, and is R2D2 or a 747-400 yours?"),
            ("Call \u{665}\u{665}\u{665}\u{660}\u{661}\u{660}\u{660}\u{662} now", "Call something now"),
            ("What is\n\u{7}www.example.org  for?", "What is something for?"),
        ] {
            assert_eq!(clean(question, names).trim_end_matches('?'), cleaned.trim_end_matches('?'), "{question}");
        }
        assert!(clean(&"why ".repeat(5000), names).chars().count() < LONGEST);
        assert_eq!(clean("Why do joggers sweat?", names), "Why do joggers sweat?", "a name inside a word is none");
    }

    #[test]
    fn a_sign_that_is_a_letter_and_a_number_is_passed_over_like_any_other() {
        for text in ["What was King Henry \u{2163} like?", "\u{2163}", "\u{2162}/\u{2163}", "\u{2160}2\u{2161}x\u{3007}9", "x\u{2163}", "\u{2163}x", "\u{bd} of \u{2167}\u{b2}"] {
            assert_eq!(clean(text, ["Alice"]), text);
        }
        // They count as digits all the same.
        assert_eq!(clean("Call \u{2160}\u{2161}\u{2162} \u{2163}-\u{2164}\u{2165}\u{2166} or \u{3007}5550100 now", []), "Call something or something now");
        // Every sign that is any kind of number, before, behind and between others.
        for sign in (0..=char::MAX as u32).filter_map(char::from_u32).filter(|c| c.is_numeric()) {
            assert_eq!(without_numbers(&format!("{sign}a{sign} {sign}")), format!("{sign}a{sign} {sign}"));
        }
    }

    #[test]
    fn questions_of_the_world_are_told_from_orders_and_from_what_is_here() {
        for text in ["Why is the sky blue?", "how do magnets work", "Explain black holes to me", "Tell me about dinosaurs"] {
            assert!(is_question(text), "{text}");
        }
        for text in ["Come here", "What is that red toy?", "What do you see?", "Can you dance?", "I like trains", ""] {
            assert!(!is_question(text), "{text}");
        }
    }

    #[test]
    fn the_big_brain_has_no_tools_and_speaks_plainly() {
        assert!(PROMPT.contains("no markdown") && PROMPT.contains("Elvis"));
        let schema = makepad_strict_json::parse(spec().parameters.as_bytes()).unwrap();
        assert!(schema.get("properties").and_then(|of| of.get("question")).is_some());
        for Provider { claude, .. } in PROVIDERS {
            assert!(claude.is_none_or(|model| makepad_ai_hub::claude_cli::accepted_model(model).is_ok()));
        }
    }
}
