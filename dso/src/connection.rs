use crate::capture::Capture;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

pub enum Source {
    Instrument(String),
    #[cfg(target_os = "macos")]
    Bonjour,
    #[cfg(makepad_os)]
    DirectDho900,
    Socket(PathBuf),
    /// A MakepadOS scope's LAN stream at `host:port`; controls travel on the same connection.
    TcpStream(String),
    Stdin,
    /// The web page that hosts this viewer.
    #[cfg(target_arch = "wasm32")]
    HostPage,
}

/// `host[:port]` for a LAN stream. A bare host or IP address gets the stream port.
fn stream_address(value: &str) -> Result<String, String> {
    let port = crate::stream::TCP_STREAM_PORT;
    if value.parse::<SocketAddr>().is_ok() {
        return Ok(value.into());
    }
    let bare = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')).unwrap_or(value);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port).to_string());
    }
    match value.rsplit_once(':') {
        None => Ok(format!("{value}:{port}")),
        Some((host, p)) if !host.is_empty() && !host.contains(':') && p.parse::<u16>().is_ok() => Ok(value.into()),
        _ => Err(format!("--stream-tcp expects host[:port], not {value}")),
    }
}

pub struct Connection {
    source: Source,
    control: Option<PathBuf>,
    screen: Option<PathBuf>,
}

/// The source of an instance whose command line and environment name none. `lane`: a devhub
/// lane's test instance (`MAKEPAD_TEST_LANE`). A scope's FPGA has one owner, its resident app; a
/// lane's instance on the scope (a live session) views that app's stream on the scope itself,
/// its controls included, and never touches the acquisition hardware.
fn platform_default(lane: bool) -> Source {
    if lane && cfg!(makepad_os) {
        return Source::TcpStream(format!("127.0.0.1:{}", crate::stream::TCP_STREAM_PORT));
    }
    #[cfg(makepad_os)]
    { Source::DirectDho900 }
    #[cfg(all(not(makepad_os), target_os = "macos"))]
    { Source::Bonjour }
    #[cfg(target_arch = "wasm32")]
    { Source::HostPage }
    #[cfg(all(not(makepad_os), not(target_os = "macos"), not(target_arch = "wasm32")))]
    { Source::Instrument("127.0.0.1:5555".into()) }
}

impl Connection {
    pub fn parse(args: impl Iterator<Item = String>, default_address: Option<String>, lane: bool) -> Result<Self, String> {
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
                "--stream-tcp" => Source::TcpStream(stream_address(&value()?)?),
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
                return Err("Choose one source: --connect, --stream-socket, --stream-tcp or --stream-stdin".into());
            }
        }
        let source = source.or_else(|| default_address.filter(|s| !s.trim().is_empty()).map(Source::Instrument))
            .unwrap_or_else(|| platform_default(lane));
        if matches!(source, Source::TcpStream(_)) && control.is_some() {
            return Err("--stream-tcp carries its own controls; omit --control-socket".into());
        }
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
        #[cfg(target_arch = "wasm32")]
        if matches!(self.source, Source::HostPage) { return true; }
        matches!(self.source, Source::Socket(_) | Source::TcpStream(_) | Source::Stdin)
    }

    pub fn start(self) -> Result<Capture, String> {
        use crate::screen_link::Side;
        let side = match &self.source {
            #[cfg(makepad_os)]
            Source::DirectDho900 => Side::Scope,
            Source::TcpStream(address) => Side::Lan(address.clone()),
            _ if self.is_viewer() => Side::None,
            _ => Side::Instrument,
        };
        crate::screen_link::configure(side, self.screen);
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
            Source::TcpStream(address) => Capture::start_tcp_stream(address),
            Source::Stdin => Capture::start_stdin(self.control),
            #[cfg(target_arch = "wasm32")]
            Source::HostPage => Capture::start_host_page(),
        }.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_sources_and_environment_precede_the_platform_default() {
        let parse = |args: &[&str], env: Option<&str>| Connection::parse(args.iter().map(|s| s.to_string()), env.map(String::from), false);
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

    #[test]
    fn a_lane_instance_on_a_scope_views_the_resident_apps_stream() {
        let parse = |args: &[&str], env: Option<&str>| Connection::parse(args.iter().map(|s| s.to_string()), env.map(String::from), true).unwrap();
        let lane = parse(&[], None);
        if cfg!(makepad_os) {
            assert!(matches!(&lane.source, Source::TcpStream(a) if a == "127.0.0.1:5558"));
            assert!(lane.is_viewer() && lane.control.is_none() && lane.screen.is_none());
        } else {
            assert!(!lane.is_viewer(), "off a scope a lane's instance keeps the platform's default");
        }
        // what the lane names comes first
        assert!(matches!(parse(&["--connect", "192.0.2.10:5555"], None).source, Source::Instrument(a) if a == "192.0.2.10:5555"));
        assert!(matches!(parse(&[], Some("192.0.2.11:5555")).source, Source::Instrument(a) if a == "192.0.2.11:5555"));
        assert!(matches!(parse(&["--stream-tcp", "192.0.2.12"], None).source, Source::TcpStream(a) if a == "192.0.2.12:5558"));
    }

    #[test]
    fn lan_stream_addresses_default_their_port_and_carry_their_own_controls() {
        let parse = |args: &[&str]| Connection::parse(args.iter().map(|s| s.to_string()), None, false);
        let address = |args: &[&str]| match parse(args) {
            Ok(Connection { source: Source::TcpStream(address), .. }) => address,
            _ => panic!("expected a LAN stream for {args:?}"),
        };
        assert_eq!(address(&["--stream-tcp", "192.0.2.10"]), "192.0.2.10:5558");
        assert_eq!(address(&["--stream-tcp", "192.0.2.10:6000"]), "192.0.2.10:6000");
        assert_eq!(address(&["--stream-tcp=dso.example"]), "dso.example:5558");
        assert_eq!(address(&["--stream-tcp", "dso.example:6000"]), "dso.example:6000");
        assert_eq!(address(&["--stream-tcp", "2001:db8::7"]), "[2001:db8::7]:5558");
        assert_eq!(address(&["--stream-tcp", "[2001:db8::7]"]), "[2001:db8::7]:5558");
        assert_eq!(address(&["--stream-tcp=[2001:db8::7]:6000"]), "[2001:db8::7]:6000");
        let viewer = parse(&["--stream-tcp", "192.0.2.10"]).unwrap();
        assert!(viewer.is_viewer() && viewer.screen.is_none() && viewer.control.is_none());
        for invalid in [&["--stream-tcp"][..], &["--stream-tcp", "dso.example:port"], &["--stream-tcp", ":6000"]] {
            assert!(parse(invalid).is_err(), "{invalid:?}");
        }
        let both = parse(&["--connect", "192.0.2.10:5555", "--stream-tcp", "192.0.2.10"]);
        assert!(matches!(both, Err(e) if e.contains("--stream-tcp")));
        let controlled = parse(&["--stream-tcp", "192.0.2.10", "--control-socket", "/tmp/control.sock"]);
        assert!(matches!(controlled, Err(e) if e.contains("own controls")));
    }
}
