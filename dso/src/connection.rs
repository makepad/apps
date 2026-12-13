use crate::capture::Capture;
use std::path::PathBuf;

pub enum Source {
    Instrument(String),
    #[cfg(target_os = "macos")]
    Bonjour,
    #[cfg(makepad_os)]
    DirectDho900,
    Socket(PathBuf),
    Stdin,
}

pub struct Connection {
    source: Source,
    control: Option<PathBuf>,
    screen: Option<PathBuf>,
}

impl Connection {
    pub fn parse(args: impl Iterator<Item = String>, default_address: Option<String>) -> Result<Self, String> {
        let mut args = args.peekable();
        let mut source = None;
        let mut control = None;
        let mut screen = None;
        while let Some(arg) = args.next() {
            let (option, inline) = arg.split_once('=').map_or((arg.as_str(), None), |(a, b)| (a, Some(b)));
            let mut value = || {
                inline.map(str::to_owned).or_else(|| args.next_if(|next| !next.starts_with("--")))
                    .filter(|s| !s.is_empty()).ok_or_else(|| format!("{option} requires a value"))
            };
            let next = match option {
                "--connect" => Source::Instrument(value()?),
                "--stream-socket" => Source::Socket(PathBuf::from(value()?)),
                "--stream-stdin" if inline.is_none() => Source::Stdin,
                "--stream-stdin" => return Err("--stream-stdin takes no argument".into()),
                "--screen-socket" => {
                    if screen.is_some() { return Err("Specify --screen-socket once".into()); }
                    screen = Some(PathBuf::from(value()?));
                    continue;
                }
                "--control-socket" => {
                    if control.is_some() { return Err("Specify --control-socket once".into()); }
                    control = Some(PathBuf::from(value()?));
                    continue;
                }
                _ => continue, // Makepad handles its own window and remote options.
            };
            if source.replace(next).is_some() {
                return Err("Choose one source: --connect, --stream-socket or --stream-stdin".into());
            }
        }
        let source = source.or_else(|| default_address.filter(|s| !s.trim().is_empty()).map(Source::Instrument))
            .unwrap_or_else(|| {
                #[cfg(makepad_os)]
                { Source::DirectDho900 }
                #[cfg(all(not(makepad_os), target_os = "macos"))]
                { Source::Bonjour }
                #[cfg(all(not(makepad_os), not(target_os = "macos")))]
                { Source::Instrument("127.0.0.1:5555".into()) }
            });
        if !matches!(source, Source::Socket(_) | Source::Stdin) && control.is_some() {
            return Err("--control-socket requires --stream-socket or --stream-stdin".into());
        }
        if screen.is_none() {
            let sibling = match &source {
                Source::Socket(path) if path.file_name().is_some_and(|name| name == "stream.sock") => Some(path),
                Source::Socket(_) | Source::Stdin => control.as_ref().filter(|p| p.file_name().is_some_and(|name| name == "control.sock")),
                _ => None,
            };
            screen = sibling.map(|path| path.with_file_name("screen.sock"));
        }
        Ok(Self {source, control, screen})
    }

    pub fn is_viewer(&self) -> bool {
        matches!(self.source, Source::Socket(_) | Source::Stdin)
    }

    pub fn start(self) -> Result<Capture, String> {
        crate::screen_link::configure(!self.is_viewer(), self.screen);
        match self.source {
            Source::Instrument(address) => {
                match address.parse() {
                    Ok(endpoint) => Capture::start(endpoint),
                    Err(_) => Capture::start_named(address),
                }
            }
            #[cfg(target_os = "macos")]
            Source::Bonjour => Capture::discover(),
            #[cfg(makepad_os)]
            Source::DirectDho900 => Capture::start_dho900_direct(),
            Source::Socket(path) => Capture::start_stream(path, self.control),
            Source::Stdin => Capture::start_stdin(self.control),
        }.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_sources_and_environment_precede_the_platform_default() {
        let parse = |args: &[&str], env: Option<&str>| Connection::parse(args.iter().map(|s| s.to_string()), env.map(String::from));
        assert!(matches!(parse(&["--connect", "one:5555"], Some("two:5555")).unwrap().source, Source::Instrument(a) if a=="one:5555"));
        assert!(parse(&["--stream-stdin"], Some("two:5555")).unwrap().is_viewer());
        assert!(matches!(parse(&[], Some("two:5555")).unwrap().source, Source::Instrument(a) if a=="two:5555"));
        assert!(parse(&["--control-socket", "/tmp/ctl"], None).is_err());
        assert_eq!(parse(&["--stream-socket", "/a/stream.sock"], None).unwrap().screen, Some("/a/screen.sock".into()));
        assert_eq!(parse(&["--stream-stdin", "--control-socket", "/b/control.sock"], None).unwrap().screen, Some("/b/screen.sock".into()));
        assert_eq!(parse(&["--screen-socket=/private/peer", "--stream-stdin"], None).unwrap().screen, Some("/private/peer".into()));
        assert!(parse(&["--screen-socket", "/a", "--screen-socket", "/b"], None).is_err());
        #[cfg(target_os = "macos")]
        assert!(matches!(parse(&["--remote"], None).unwrap().source, Source::Bonjour));
        #[cfg(not(target_os = "macos"))]
        assert!(matches!(parse(&[], None).unwrap().source, Source::Instrument(_)));
    }
}
