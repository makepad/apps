#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Who { Lead, Agent, Architect, User }

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Fix {
    DropOrphan { upstream: String, item: String, name: Option<String> },
    AddOrphan { upstream: String, item: String, name: Option<String>, users: Vec<String> },
    DropRemove { upstream: String, item: String },
    AddRemove { upstream: String, item: String, uses: String, also: Vec<String> },
    RetargetRemove { upstream: String, item: String, uses: String, also: Vec<String> },
    DropSkip { krate: String, item: String },
    AddModuleSkip { krate: String, item: String, reason: String },
}

#[derive(Clone, Debug)]
pub struct Stop {
    pub class: &'static str,
    pub who: Who,
    pub message: String,
    pub fix: Option<Fix>,
}

impl Stop {
    pub(crate) fn rule(class: &'static str, message: String, fix: Option<Fix>) -> Self {
        Self { class, who: if fix.is_some() { Who::Agent } else { Who::Architect }, message, fix }
    }
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self { class: "internal", who: Who::Lead, message, fix: None }
    }
}

pub fn messages(stops: &[Stop]) -> String {
    stops.iter().map(|s| s.message.as_str()).collect::<Vec<_>>().join("\n")
}
