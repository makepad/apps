//! What is said about the lights: understood without a model where it is short and clear, and as the
//! model's tools.
use super::{Action, Backend, HomeOrder, HomeView};
use makepad_ai_hub::local_llm::ToolSpec;

pub const NO_LIGHTS: &str = "I don't know any lights in this room yet. You can connect some on my Home page!";

const COLORS: [(&str, [u8; 3]); 20] = [
    ("red", [255, 0, 0]), ("green", [0, 255, 0]), ("blue", [0, 60, 255]), ("yellow", [255, 210, 0]), ("orange", [255, 120, 0]), ("purple", [140, 0, 255]), ("violet", [140, 0, 255]),
    ("pink", [255, 80, 160]), ("magenta", [255, 0, 200]), ("cyan", [0, 255, 255]), ("turquoise", [0, 230, 190]), ("teal", [0, 180, 160]), ("lime", [160, 255, 0]), ("gold", [255, 170, 30]),
    ("amber", [255, 150, 20]), ("lavender", [190, 150, 255]), ("white", [255, 255, 255]), ("warm", [255, 170, 90]), ("cool", [200, 220, 255]), ("cold", [200, 220, 255]),
];
/// What may stand before a colour.
const SHADES: [&str; 10] = ["warm", "cozy", "cosy", "bright", "light", "dark", "soft", "nice", "deep", "cool"];
const LIGHTS: [&str; 4] = ["light", "lights", "lamp", "lamps"];
const ROOMS: [&str; 14] = ["room", "kitchen", "bedroom", "bathroom", "hall", "hallway", "office", "garage", "garden", "attic", "studio", "basement", "nursery", "workshop"];
const BEFORE: [&str; 13] = ["please", "can", "could", "would", "will", "you", "now", "and", "just", "then", "okay", "ok", "hey"];
const AFTER: [&str; 8] = ["please", "now", "for", "me", "us", "thanks", "again", "then"];
/// None of these is in a light's name: the sentence says something else.
const TALK: [&str; 40] = [
    "why", "what", "who", "how", "when", "where", "which", "is", "are", "was", "were", "do", "does", "did", "dont", "don't", "not", "never", "if", "i", "he", "she", "they", "we", "see", "saw", "turned",
    "leave", "keep", "story", "about", "like", "and", "or", "off", "on", "turn", "switch", "traffic", "to",
];

fn is_among(words: &[&str], word: &str) -> bool {
    words.contains(&word)
}

/// The words of a name as they are said: small, without marks and articles.
pub fn plain(name: &str) -> String {
    let small = name.to_lowercase().replace(['\'', '’'], "");
    small.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty() && !is_among(&["the", "my", "our", "your"], word)).collect::<Vec<_>>().join(" ")
}

/// A colour by name, or as `#rrggbb`.
fn color(words: &[&str]) -> Option<[u8; 3]> {
    let (last, shades) = words.split_last()?;
    if let Some(hex) = last.strip_prefix('#').filter(|hex| shades.is_empty() && hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())) {
        let rgb = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        return Some([rgb[1], rgb[2], rgb[3]]);
    }
    if !shades.iter().all(|shade| is_among(&SHADES, shade)) {
        return None;
    }
    let last = if *last == "white" { shades.iter().find(|shade| is_among(&["warm", "cool"], shade)).unwrap_or(last) } else { last };
    COLORS.iter().find(|(name, _)| name == last).map(|(_, rgb)| *rgb)
}

fn number(word: &str) -> Option<f32> {
    const SAID: [(&str, u8); 14] = [
        ("zero", 0), ("five", 5), ("ten", 10), ("fifteen", 15), ("twenty", 20), ("thirty", 30), ("forty", 40), ("fifty", 50), ("half", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90), ("full", 100),
    ];
    let percent = SAID.iter().find(|(name, _)| *name == word).map(|(_, value)| *value).or_else(|| word.trim_end_matches('%').parse().ok())?;
    (percent <= 100).then(|| f32::from(percent) / 100.)
}

/// `twenty`, `20 percent`, `half`.
fn level(words: &[&str]) -> Option<f32> {
    match words {
        ["a", "hundred", "percent"] | ["hundred", "percent"] | ["full" | "maximum", "brightness"] => Some(1.),
        [one] | [one, "percent" | "%"] => number(one),
        ["half", "brightness"] => Some(0.5),
        _ => None,
    }
}

/// The lights or the room that these words name; empty for all lights.
fn target(words: &[&str]) -> Option<String> {
    // The duck's own.
    if matches!(words, ["your", "light" | "lamp"]) {
        return Some("elvis lamp".into());
    }
    let words: Vec<_> = words.iter().copied().skip_while(|word| is_among(&["all", "of", "the", "my", "our", "every"], word)).collect();
    // "the lights in the kitchen"
    if let [light, "in" | "of", rest @ ..] = &words[..] {
        return is_among(&LIGHTS, light).then(|| target_name(rest)).flatten().filter(|name| !name.is_empty());
    }
    let last = words.last()?;
    if matches!(words[..], ["light" | "lights" | "lamp" | "lamps"]) {
        return Some(String::new());
    }
    (is_among(&LIGHTS, last) || is_among(&ROOMS, last)).then(|| target_name(&words)).flatten()
}

fn target_name(words: &[&str]) -> Option<String> {
    (words.len() <= 5 && !words.iter().any(|word| is_among(&TALK, word))).then(|| plain(&words.join(" ")))
}

fn scene(words: &[&str]) -> Option<&'static str> {
    let has_word = |words: &[&str]| words.iter().any(|word| matches!(*word, "mode" | "scene" | "light" | "lights" | "lighting"));
    // "let's have a movie night", "start party mode"
    let mut rest = words;
    while let [first, more @ ..] = rest {
        if !is_among(&["lets", "let's", "have", "a", "start", "set", "put", "on", "turn", "go", "to", "the", "its", "it's", "time", "for", "make", "it", "activate"], first) {
            break;
        }
        rest = more;
    }
    let is_made = words.starts_with(&["make", "it"]);
    match rest {
        ["movie", "night" | "time"] | ["movie", "night" | "time", _] | ["movie", "mode" | "scene" | "lights" | "light"] if rest.len() < 3 || has_word(&rest[2..]) => Some("Movie Night"),
        ["party", "lights" | "light" | "mode" | "scene" | "time"] => Some("Party"),
        ["cozy" | "cosy", more @ ..] if has_word(more) && more.len() == 1 || is_made && more.is_empty() || is_made && more == ["in", "here"] => Some("Cozy"),
        ["morning", "lights" | "light" | "mode" | "scene"] => Some("Morning"),
        ["everything" | "all", "off"] if words.len() == rest.len() => Some("All Off"),
        _ => match words {
            ["turn" | "switch", "everything", "off"] | ["turn" | "switch", "off", "everything"] | ["turn" | "switch", "it", "all", "off"] => Some("All Off"),
            _ => None,
        },
    }
}

/// Understands an order about lights or scenes at once. `words`: small, without marks and without the
/// duck's name. `None` unless all of it is that order: anything else is for the model.
pub fn understand(words: &str) -> Option<HomeOrder> {
    let words: Vec<_> = words.split_whitespace().collect();
    let from = words.iter().take_while(|word| is_among(&BEFORE, word)).count();
    let to = words.len() - words.iter().rev().take_while(|word| is_among(&AFTER, word)).count();
    let words = words.get(from..to)?;
    // More than anybody needs for it.
    if words.is_empty() || words.len() > 14 {
        return None;
    }
    if let Some(name) = scene(words) {
        return Some(HomeOrder::Scene(name.into()));
    }
    let set = |of: &[&str], action, level, color| Some(HomeOrder::Set { target: target(of)?, action, level, color });
    let switch = |of: &[&str], how: &str| set(of, if how == "on" { Action::On } else { Action::Off }, None, None);
    match words {
        ["lights" | "light", "out"] => return switch(&["lights"], "off"),
        ["turn" | "switch" | "put" | "flip", how @ ("on" | "off"), of @ ..] | ["turn" | "switch" | "put" | "flip", of @ .., how @ ("on" | "off")] => return switch(of, how),
        ["kill", of @ ..] => return switch(of, "off"),
        [of @ .., how @ ("on" | "off")] => return switch(of, how),
        _ => {}
    }
    // "... to twenty percent", "... to blue", and how it was asked for.
    let (order, to) = match words.iter().rposition(|word| *word == "to" || *word == "at") {
        Some(at) => (&words[..at], Some(&words[at + 1..])),
        None => (words, None),
    };
    let (of, action) = match order {
        ["dim" | "lower", of @ .., "down"] | ["dim" | "lower" | "darken", of @ ..] | ["turn", "down", of @ ..] | ["turn", of @ .., "down"] | ["make", of @ .., "dimmer" | "darker"] => (of, Action::Dim),
        ["brighten", of @ .., "up"] | ["brighten" | "raise", of @ ..] | ["turn", "up", of @ ..] | ["turn", of @ .., "up"] | ["make", of @ .., "brighter"] => (of, Action::Brighten),
        ["set" | "make" | "turn" | "change" | "put", of @ ..] => (of, Action::Set),
        of => (of, Action::Set),
    };
    if let Some(to) = to {
        return match (level(to), color(to)) {
            (Some(level), _) => set(of, action, Some(level), None),
            (_, Some(rgb)) if action == Action::Set => set(of, action, None, Some(rgb)),
            _ => None,
        };
    }
    if action != Action::Set {
        return set(of, action, None, None);
    }
    // "make the lights warm orange": the longest name that leaves a colour or a level.
    (1..of.len()).rev().find_map(|at| {
        let (of, how) = of.split_at(at);
        let (level, color) = (level(how), color(how));
        if level.is_none() && color.is_none() { None } else { set(of, Action::Set, level, color) }
    })
}

/// The devices that a name means, and how to call them; or why there are none. Those of a backend that is
/// switched off are none.
pub fn find(view: &HomeView, target: &str) -> Result<(Vec<usize>, String), String> {
    let (mut of, name) = named(view, target)?;
    let backend = of.first().map(|i| view.devices[*i].backend);
    of.retain(|i| view.is_enabled(view.devices[*i].backend));
    match backend {
        Some(backend) if of.is_empty() => Err(backend.refusal()),
        _ => Ok((of, name)),
    }
}

/// A [`plain`] name without the word for a light at its end.
fn stem(name: &str) -> &str {
    name.rsplit_once(' ').filter(|(_, last)| is_among(&LIGHTS, last)).map_or(name, |(rest, _)| rest)
}

/// What the duck's own lamp is called besides its name.
const ELVIS: [&str; 4] = ["elvis", "duck", "elviss", "head"];

/// Whether the words mean the duck's own lamp, for whoever may not switch it.
pub fn is_elvis(target: &str) -> bool {
    let name = plain(target);
    name == "lamp" || stem(&name) == "face" || is_among(&ELVIS, stem(&name))
}

fn named(view: &HomeView, target: &str) -> Result<(Vec<usize>, String), String> {
    let name = plain(target);
    if matches!(name.as_str(), "" | "all" | "everything" | "light" | "lights" | "all lights" | "all light" | "home" | "house") {
        let all = view.all_lights();
        return if all.is_empty() { Err(NO_LIGHTS.into()) } else { Ok((all, "Lights".into())) };
    }
    let devices = |is: &dyn Fn(&str) -> bool| -> Vec<usize> { (0..view.devices.len()).filter(|i| is(&plain(&view.devices[*i].name))).collect() };
    let first = |of: Vec<usize>| {
        let name = view.devices[of[0]].name.clone();
        Ok((of, name))
    };
    let exact = devices(&|of| of == name);
    if !exact.is_empty() {
        return first(exact);
    }
    if let Some(room) = view.rooms.iter().find(|room| stem(&plain(&room.name)) == stem(&name)) {
        return Ok((room.devices.clone(), format!("{} lights", room.name)));
    }
    let alike = devices(&|of| stem(of) == stem(&name));
    if !alike.is_empty() {
        return first(alike);
    }
    let of = |backend| view.devices.iter().position(|device| device.backend == backend).map(|i| (vec![i], view.devices[i].name.clone()));
    let by_kind = match stem(&name) {
        "rig" | "stage" | "disco" | "dmx" | "party" | "washes" | "wash" => of(Backend::ArtNet),
        own if is_among(&ELVIS, own) => of(Backend::Elvis),
        _ => None,
    };
    by_kind.ok_or_else(|| if view.all_lights().is_empty() { NO_LIGHTS.into() } else { format!("I don't know a light called {}.", stem(&name).chars().take(40).collect::<String>()) })
}

const ACTIONS: [(&str, Action); 6] = [("on", Action::On), ("off", Action::Off), ("toggle", Action::Toggle), ("dim", Action::Dim), ("brighten", Action::Brighten), ("set", Action::Set)];

pub fn specs() -> Vec<ToolSpec> {
    let tool = |name: &str, words: &str, properties: &str, required: &str| {
        ToolSpec::new(name, words, format!(r#"{{"type":"object","properties":{{{properties}}},"required":[{required}],"additionalProperties":false}}"#))
    };
    vec![
        tool("home_control", "Switches, dims or colours the lights at home.",
            r#""target":{"type":"string","description":"a light or a room by its name from home_status; leave it out for all lights"},"action":{"type":"string","enum":["on","off","toggle","dim","brighten","set"]},"brightness":{"type":"number","description":"percent, 0 to 100"},"color":{"type":"string","description":"a simple colour name or #rrggbb"}"#, r#""action""#),
        tool("home_scene", "Sets the whole home for an occasion.", r#""name":{"type":"string","enum":["Morning","Cozy","Movie Night","Party","All Off"]}"#, r#""name""#),
        tool("home_status", "The rooms and lights at home, which are on, and the scenes.", "", ""),
    ]
}

/// Reads a call of one of the [`specs`]; `None` for any other tool.
pub fn read_call(name: &str, args: &[(String, String)]) -> Option<Result<HomeOrder, String>> {
    let known: &[&str] = match name {
        "home_control" => &["target", "action", "brightness", "color"],
        "home_scene" => &["name"],
        "home_status" => &[],
        _ => return None,
    };
    let read = || {
        for (i, (key, _)) in args.iter().enumerate() {
            if !known.contains(&key.as_str()) {
                return Err(format!("{name} takes no {key}"));
            }
            if args[..i].iter().any(|(before, _)| before == key) {
                return Err(format!("{key} is given twice"));
            }
        }
        let get = |key: &str| args.iter().find(|(name, _)| name == key).map(|(_, value)| value.trim().trim_matches('"')).filter(|value| !value.is_empty() && *value != "null");
        match name {
            "home_status" => return Ok(HomeOrder::Status),
            "home_scene" => return Ok(HomeOrder::Scene(get("name").ok_or("name is missing")?.into())),
            _ => {}
        }
        let said = get("action").ok_or("action is missing")?;
        let action = ACTIONS.iter().find(|(name, _)| said.eq_ignore_ascii_case(name)).ok_or_else(|| format!("there is no action {said:?}"))?.1;
        let level = get("brightness").map(|value| value.trim_end_matches('%').trim().parse::<f32>().ok().filter(|value| (0. ..=100.).contains(value)).ok_or_else(|| format!("brightness must be 0 to 100, not {value:?}")));
        let color = get("color").map(|value| {
            let small = value.to_lowercase();
            color(&small.split_whitespace().collect::<Vec<_>>()).ok_or_else(|| format!("I don't know the colour {value:?}; give it as #rrggbb"))
        });
        let (level, color) = (level.transpose()?.map(|value| value / 100.), color.transpose()?);
        if action == Action::Set && level.is_none() && color.is_none() {
            return Err("set needs a brightness or a color".into());
        }
        Ok(HomeOrder::Set { target: get("target").unwrap_or_default().into(), action, level, color })
    };
    Some(read())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(target: &str, action: Action, level: Option<f32>, color: Option<[u8; 3]>) -> Option<HomeOrder> {
        Some(HomeOrder::Set { target: target.into(), action, level, color })
    }

    #[test]
    fn short_orders_need_no_model() {
        use Action::*;
        for (words, order) in [
            ("turn off the lights", set("", Off, None, None)), ("turn the lights off", set("", Off, None, None)), ("lights on", set("", On, None, None)), ("lights out", set("", Off, None, None)),
            ("can you please turn on all the lights for me", set("", On, None, None)), ("switch the light on please", set("", On, None, None)),
            ("turn on the desk lamp", set("desk lamp", On, None, None)), ("turn off the lights in the living room", set("living room", Off, None, None)), ("turn off the kitchen", set("kitchen", Off, None, None)),
            ("dim the lights", set("", Dim, None, None)), ("dim the living room", set("living room", Dim, None, None)), ("dim the lights to 20 percent", set("", Dim, Some(0.2), None)),
            ("turn the lights down", set("", Dim, None, None)), ("make the bedroom lights brighter", set("bedroom lights", Brighten, None, None)), ("turn up the lights", set("", Brighten, None, None)),
            ("set the lights to half", set("", Set, Some(0.5), None)), ("make the lights blue", set("", Set, None, Some([0, 60, 255]))), ("make the desk light blue", set("desk light", Set, None, Some([0, 60, 255]))),
            ("make the lights warm cozy orange", set("", Set, None, Some([255, 120, 0]))), ("change the lights to warm white", set("", Set, None, Some([255, 170, 90]))), ("turn on your lamp", set("elvis lamp", On, None, None)), ("turn on the lamp", set("", On, None, None)), ("lights red", set("", Set, None, Some([255, 0, 0]))),
        ] {
            assert_eq!(understand(words), order, "{words}");
        }
        for (words, name) in [
            ("movie night", "Movie Night"), ("lets have a movie night", "Movie Night"), ("movie mode", "Movie Night"), ("party lights", "Party"), ("start party mode", "Party"), ("cozy lights", "Cozy"), ("make it cozy", "Cozy"),
            ("morning scene", "Morning"), ("everything off", "All Off"), ("turn everything off", "All Off"),
        ] {
            assert_eq!(understand(words), Some(HomeOrder::Scene(name.into())), "{words}");
        }
    }

    #[test]
    fn whatever_else_is_said_about_light_goes_to_the_model() {
        for words in [
            "", "please", "what is a light year", "why are the lights off", "dont turn off the lights", "do not turn off the lights", "leave the lights on", "turn off the music", "turn on", "turn off", "are the lights on", "dance party",
            "party", "good morning", "traffic lights red", "what is movie night", "tell me about movie night", "tell me a story about the light", "make me a sandwich", "set the lights to eleven thousand", "set the lights to 120",
            "dim sum", "is it cozy", "it is cozy", "light", "lamp", "blue", "make it blue", "the sky is blue", "turn off the lights and tell me a story", "how do you turn on the lights", "come on", "hold on", "what are you up to",
        ] {
            assert_eq!(understand(words), None, "{words}");
        }
    }

    #[test]
    fn a_models_call_is_read_strictly() {
        let read = |name: &str, args: &[(&str, &str)]| read_call(name, &args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect::<Vec<_>>());
        assert_eq!(read("home_control", &[("target", "Desk"), ("action", "set"), ("brightness", "20"), ("color", "#ff8000")]), Some(Ok(set("Desk", Action::Set, Some(0.2), Some([255, 128, 0])).unwrap())));
        assert_eq!(read("home_control", &[("action", "OFF")]), Some(Ok(set("", Action::Off, None, None).unwrap())));
        assert_eq!(read("home_status", &[]), Some(Ok(HomeOrder::Status)));
        assert_eq!(read("walk", &[]), None);
        for args in [
            &[][..], &[("action", "explode")], &[("action", "set")], &[("action", "on"), ("action", "off")], &[("action", "on"), ("brightness", "101")], &[("action", "on"), ("brightness", "NaN")], &[("action", "on"), ("color", "#12345é")],
            &[("action", "on"), ("smoke", "1")],
        ] {
            assert!(matches!(read("home_control", args), Some(Err(_))), "{args:?}");
        }
        assert!(matches!(read("home_scene", &[]), Some(Err(_))));
        for spec in specs() {
            assert!(read_call(&spec.name, &[]).is_some());
            makepad_strict_json::parse(spec.parameters.as_bytes()).unwrap();
        }
    }
}
