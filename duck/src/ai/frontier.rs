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

/// The question as it may leave the house: nobody's name, no address, no number that somebody could be reached
/// or found by. `names` are those the duck knows.
pub fn clean<'a>(question: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let parts: Vec<String> = names.into_iter().flat_map(|name| name.split([' ', '-'])).filter(|part| part.chars().count() > 1).map(str::to_lowercase).collect();
    let is_named = |word: &str| {
        let core = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        let core = core.strip_suffix("'s").or(core.strip_suffix("’s")).unwrap_or(&core);
        parts.iter().any(|part| part == core)
    };
    let is_address = |word: &str| word.contains('@') || word.contains("://") || word.to_ascii_lowercase().starts_with("www.");
    let mut out = String::new();
    for word in question.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()) {
        let word = if is_address(word) || word.chars().filter(char::is_ascii_digit).count() >= 7 {
            "something"
        } else if is_named(word) {
            // Two parts of one name are one friend.
            if out.ends_with("a friend") { continue }
            "a friend"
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

/// A conversation with it: only what [`clean`] made goes in.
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
            ("Write to kid@example.org or call 555 0100200 about whales", "Write to something or call 555 something about whales"),
            ("What is\n\u{7}www.example.org  for?", "What is something for?"),
        ] {
            assert_eq!(clean(question, names).trim_end_matches('?'), cleaned.trim_end_matches('?'), "{question}");
        }
        assert!(clean(&"why ".repeat(5000), names).chars().count() < LONGEST);
        assert_eq!(clean("Why do joggers sweat?", names), "Why do joggers sweat?", "a name inside a word is none");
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
