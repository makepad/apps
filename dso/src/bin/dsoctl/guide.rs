const HELP: &str = include_str!("help.txt");
const GUIDE: &str = include_str!("guide.txt");
const API: &str = include_str!("api.txt");
const VOLTAGE: &str = include_str!("voltage.splash");
pub(super) const SHIPPING_PANEL: &str = concat!(
    "mod.dso.panel = fn(code, delta) { mod.dso.default_panel(code, delta) }\n",
    include_str!("../../audio.splash"), "\n",
    include_str!("../../instrument.splash"),
);

pub(super) enum Command<'a> {
    Print(&'static str),
    Restore,
    Eval(&'a [String]),
}

pub(super) fn command(args: &[String]) -> Result<Command<'_>, &'static str> {
    match args.split_first() {
        None => Ok(Command::Eval(args)),
        Some((first, rest)) => match (first.as_str(), rest) {
            ("-h" | "--help", []) => Ok(Command::Print(HELP)),
            ("--guide", []) => Ok(Command::Print(GUIDE)),
            ("--api", []) => Ok(Command::Print(API)),
            ("--example", [name]) if name == "voltage" => Ok(Command::Print(VOLTAGE)),
            ("--example", _) => Err("usage: dsoctl --example voltage"),
            ("--restore-ui", []) => Ok(Command::Restore),
            ("--", _) => Ok(Command::Eval(rest)),
            (flag, _) if flag.starts_with("--") || flag == "-h" => {
                Err("unknown option or extra arguments; run dsoctl --help")
            }
            _ => Ok(Command::Eval(args)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_commands_are_local_and_restore_uses_the_shipping_layout() {
        for (words, wanted) in [
            (vec!["--help"], HELP), (vec!["--guide"], GUIDE),
            (vec!["--api"], API), (vec!["--example", "voltage"], VOLTAGE),
        ] {
            let words: Vec<_> = words.into_iter().map(str::to_owned).collect();
            assert!(matches!(command(&words), Ok(Command::Print(text)) if text == wanted));
        }
        assert!(matches!(command(&["--restore-ui".into()]), Ok(Command::Restore)));
        assert!(SHIPPING_PANEL.ends_with(include_str!("../../instrument.splash")));
        assert!(SHIPPING_PANEL.len() <= crate::endpoint::MAX_SOURCE);
        assert!(matches!(command(&[]), Ok(Command::Eval([]))));
        assert!(matches!(command(&["-1".into()]), Ok(Command::Eval([s])) if s == "-1"));
        assert!(command(&["--example".into(), "missing".into()]).is_err());
        assert!(command(&["--restore-ui".into(), "extra".into()]).is_err());
    }
}
