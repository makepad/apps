//! One wish of an agent, read into calls of the very tools that the local model uses. So there is one way from a mind
//! to the duck, with the same refusals, whoever thinks.
use super::View;
use crate::world::entities::EntityKind;

/// The arguments of a request, each a text.
pub type Args = Vec<(String, String)>;

/// What an agent wants done.
#[derive(Clone, Debug, PartialEq)]
pub struct ActSkill {
    pub kind: &'static str,
    /// The tools' names and arguments, one after the other. The last one's answer is the skill's.
    pub calls: Vec<(&'static str, Args)>,
    pub uses: Uses,
}

/// The part of the duck that a skill needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uses {
    /// It walks or turns on the spot.
    Legs,
    /// Its head moves, which a walk needs to see where it goes.
    Head,
    /// Its voice, its lights, the home or the projector: they go along with everything else.
    Nothing,
    /// It ends what moves the duck.
    Stop,
}

/// How far the head nods and shakes, rad.
const NOD: [&str; 4] = ["0.3", "-0.1", "0.3", "0"];
const SHAKE: [&str; 4] = ["0.4", "-0.4", "0.4", "0"];

/// Takes an argument out of the list; one that is given twice is left over, and told.
pub fn take(args: &mut Args, name: &str) -> Option<String> {
    let at = args.iter().position(|(key, _)| key == name)?;
    Some(args.remove(at).1)
}

fn needed(args: &mut Args, name: &str) -> Result<String, String> {
    take(args, name).filter(|value| !value.trim().is_empty()).ok_or_else(|| format!("{name} is missing"))
}

pub fn flag(args: &mut Args, name: &str, otherwise: bool) -> Result<bool, String> {
    Ok(match take(args, name).as_deref() {
        None => otherwise,
        Some("true" | "1") => true,
        Some("false" | "0") => false,
        Some(other) => return Err(format!("{name} must be true or false, not {other:?}")),
    })
}

pub fn number(args: &mut Args, name: &str) -> Result<Option<f64>, String> {
    take(args, name).map(|value| value.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{name} must be a number, not {value:?}"))).transpose()
}

/// What is left over was not asked for.
pub fn nothing_else(args: &Args) -> Result<(), String> {
    args.first().map_or(Ok(()), |(key, _)| Err(format!("there is no use for {key} here")))
}

/// `#rrggbb` from that or from `r,g,b`.
fn color(text: &str) -> Result<String, String> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!("#{hex}"));
    }
    let rgb: Vec<_> = text.trim().trim_matches(['[', ']']).split(',').map(|part| part.trim().parse::<u8>()).collect();
    match rgb[..] {
        [Ok(r), Ok(g), Ok(b)] => Ok(format!("#{r:02x}{g:02x}{b:02x}")),
        _ => Err(format!("rgb must be three numbers from 0 to 255, not {text:?}")),
    }
}

impl ActSkill {
    pub fn read(mut args: Args, view: &View) -> Result<Self, String> {
        let op = needed(&mut args, "op")?;
        let pair = |key: &str, value: String| (key.to_string(), value);
        let one = |tool: &'static str, args: Args| vec![(tool, args)];
        let (kind, uses, calls) = match op.as_str() {
            "go_to" => {
                let calls = match take(&mut args, "place") {
                    Some(place) if view.knows_place(&place) => one("go_to_place", vec![pair("name", place)]),
                    Some(thing) => one("walk_to_object", vec![pair("object", thing)]),
                    None => one("go_to_point", vec![pair("x", needed(&mut args, "x")?), pair("y", needed(&mut args, "y")?)]),
                };
                ("go_to", Uses::Legs, calls)
            }
            "explore_frontier" => ("explore_frontier", Uses::Legs, one("explore_frontier", take(&mut args, "max_dist_m").map(|most| pair("max_dist_m", most)).into_iter().collect())),
            "scan_room" => ("scan_room", Uses::Legs, one("scan_surroundings", vec![])),
            "look_at" => {
                let to = [("yaw_rad", "head_yaw"), ("pitch_rad", "head_pitch")].into_iter().filter_map(|(from, to)| take(&mut args, from).map(|value| pair(to, value)));
                ("look_at", Uses::Head, one("look_head", to.collect()))
            }
            "follow" => {
                let target = needed(&mut args, "target")?;
                let calls = if target == "person" { one("follow_me", vec![]) } else { one("walk_to_object", vec![pair("object", target)]) };
                ("follow", Uses::Legs, calls)
            }
            "kick" => {
                if let Some(id) = number(&mut args, "object_id")? {
                    let is_ball = view.world().is_some_and(|world| world.entities.iter().flatten().any(|entity| f64::from(entity.id) == id && entity.kind == EntityKind::Ball));
                    if !is_ball {
                        return Err(format!("{id} is no ball that the duck knows of"));
                    }
                }
                ("kick", Uses::Legs, one("kick_ball", vec![]))
            }
            "speak" => ("speak", Uses::Nothing, one("say", vec![pair("text", needed(&mut args, "text")?)])),
            "emote" => {
                let turns = |key: &str, steps: [&str; 4]| steps.map(|to| ("look_head", vec![pair(key, to.into())])).to_vec();
                let (uses, calls) = match needed(&mut args, "kind")?.as_str() {
                    feeling @ ("happy" | "curious") => (Uses::Nothing, one("set_emotion", vec![pair("emotion", feeling.into())])),
                    "nod" => (Uses::Head, turns("head_pitch", NOD)),
                    "shake" => (Uses::Head, turns("head_yaw", SHAKE)),
                    "dance" => (Uses::Legs, one("dance_party", vec![])),
                    "quack" => (Uses::Nothing, one("sound_call", vec![pair("call", "quack".into())])),
                    other => return Err(format!("kind must be one of happy, curious, nod, shake, dance, quack, not {other:?}")),
                };
                ("emote", uses, calls)
            }
            "lights" => {
                let target = take(&mut args, "target").unwrap_or_default();
                if crate::home::words::is_elvis(&target) {
                    return Err("the duck's own lamp shows that an agent is in charge".into());
                }
                let rgb = take(&mut args, "rgb").map(|rgb| color(&rgb)).transpose()?;
                let on = if args.iter().any(|(key, _)| key == "on") { Some(flag(&mut args, "on", true)?) } else { None };
                let action = match (on, &rgb) {
                    (Some(false), _) => "off",
                    (_, Some(_)) => "set",
                    (Some(true), None) => "on",
                    (None, None) => return Err("on or rgb is missing".into()),
                };
                let mut calls = vec![pair("target", target), pair("action", action.into())];
                calls.extend(rgb.filter(|_| action == "set").map(|rgb| pair("color", rgb)));
                ("lights", Uses::Nothing, one("home_control", calls))
            }
            "project" => {
                let tool = match needed(&mut args, "kind")?.as_str() {
                    "splash" => "project_motion",
                    "model" => "project_model_3d",
                    "synth" => "play_synth",
                    "browser" => "project_web",
                    "clear" => "clear_projector",
                    other => return Err(format!("kind must be one of splash, model, synth, browser, clear, not {other:?}")),
                };
                if tool != "clear_projector" && !args.iter().any(|(key, _)| key == "title") {
                    args.push(pair("title", "Elvis".into()));
                }
                // The tool knows best what it takes.
                ("project", Uses::Nothing, one(tool, std::mem::take(&mut args)))
            }
            "remember_place" => ("remember_place", Uses::Nothing, one("save_place", vec![pair("name", needed(&mut args, "name")?)])),
            "stop" => ("stop", Uses::Stop, one("stop", vec![])),
            other => return Err(format!("there is no op {other:?}")),
        };
        nothing_else(&args)?;
        Ok(Self { kind, calls, uses })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[(&str, &str)]) -> Result<ActSkill, String> {
        let mut view = View::default();
        view.places.push(("desk".into(), [1., 0.], true));
        ActSkill::read(args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), &view)
    }

    #[test]
    fn every_wish_becomes_calls_of_the_models_own_tools() {
        let tools: Vec<_> = crate::ai::all_tools().into_iter().map(|spec| spec.name).collect();
        for (args, tool, uses) in [
            (&[("op", "go_to"), ("place", "The Desk")][..], "go_to_place", Uses::Legs), (&[("op", "go_to"), ("place", "couch")], "walk_to_object", Uses::Legs),
            (&[("op", "go_to"), ("x", "1.2"), ("y", "-0.4")], "go_to_point", Uses::Legs), (&[("op", "explore_frontier"), ("max_dist_m", "2.5")], "explore_frontier", Uses::Legs),
            (&[("op", "scan_room")], "scan_surroundings", Uses::Legs), (&[("op", "look_at"), ("yaw_rad", "0.4"), ("pitch_rad", "0.1")], "look_head", Uses::Head),
            (&[("op", "follow"), ("target", "person")], "follow_me", Uses::Legs), (&[("op", "follow"), ("target", "7")], "walk_to_object", Uses::Legs), (&[("op", "kick")], "kick_ball", Uses::Legs),
            (&[("op", "speak"), ("text", "Hi")], "say", Uses::Nothing), (&[("op", "emote"), ("kind", "nod")], "look_head", Uses::Head), (&[("op", "emote"), ("kind", "dance")], "dance_party", Uses::Legs),
            (&[("op", "lights"), ("target", "desk"), ("rgb", "255, 200,120")], "home_control", Uses::Nothing), (&[("op", "project"), ("kind", "splash"), ("splash_code", "x")], "project_motion", Uses::Nothing),
            (&[("op", "project"), ("kind", "clear")], "clear_projector", Uses::Nothing), (&[("op", "remember_place"), ("name", "desk")], "save_place", Uses::Nothing), (&[("op", "stop")], "stop", Uses::Stop),
        ] {
            let skill = read(args).unwrap();
            assert!(skill.calls.iter().all(|(name, _)| *name == tool && tools.iter().any(|known| known == name)) && skill.uses == uses, "{skill:?}");
        }
        for own in ["lamp", "The Lamp", "face", "Elvis", "elvis lamp", "Elvis's lamp", "Elvis’s light", " your  duck! ", "elviss", "HEAD", "the head lamp"] {
            assert!(read(&[("op", "lights"), ("target", own), ("on", "true")]).unwrap_err().contains("own lamp"), "{own}");
        }
        assert!(read(&[("op", "lights"), ("target", "head of the bed"), ("on", "true")]).is_ok());
        let lights = read(&[("op", "lights"), ("rgb", "[255,200,120]")]).unwrap();
        assert_eq!(lights.calls[0].1.last().unwrap().1, "#ffc878");
    }

    #[test]
    fn what_is_not_understood_is_refused_whole() {
        for args in [
            &[][..], &[("op", "fly")], &[("op", "go_to")], &[("op", "go_to"), ("x", "1")], &[("op", "stop"), ("hard", "1")], &[("op", "scan_room"), ("op", "stop")], &[("op", "kick"), ("object_id", "3")],
            &[("op", "emote"), ("kind", "sad")], &[("op", "lights")], &[("op", "lights"), ("target", "lamp"), ("on", "false")], &[("op", "lights"), ("rgb", "1,2")], &[("op", "lights"), ("on", "maybe")], &[("op", "project"), ("kind", "film")],
        ] {
            assert!(read(args).is_err(), "{args:?}");
        }
    }
}
