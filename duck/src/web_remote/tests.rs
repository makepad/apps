use super::*;
use makepad_duck_remote_proto::{split_live, Link};
use makepad_wasm_remote::{builder::NoCompiler, bundle::SourceFingerprintCache};
use std::io::{Read, Write};
use std::net::TcpStream;

/// A browser's WebSocket to `/ws/duck`.
struct Page(TcpStream);

fn ask(port: u16, path: &str, more: &str) -> (TcpStream, String) {
    let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(socket, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{more}\r\n").unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        socket.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    (socket, String::from_utf8(head).unwrap())
}

const UPGRADE: &str = "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";

impl Page {
    fn open(port: u16) -> Self {
        let (socket, head) = ask(port, "/ws/duck", &format!("Origin: http://127.0.0.1:{port}\r\n{UPGRADE}"));
        assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
        Self(socket)
    }

    /// Sends a line, masked as a browser masks it.
    fn line(&mut self, text: &str) { self.frame(0x81, text.as_bytes()) }

    fn frame(&mut self, first: u8, bytes: &[u8]) {
        assert!(bytes.len() < 126);
        let mask = [9, 8, 7, 6];
        let mut frame = vec![first, 0x80 | bytes.len() as u8];
        frame.extend(mask);
        frame.extend(bytes.iter().zip(mask.iter().cycle()).map(|(byte, mask)| byte ^ mask));
        self.0.write_all(&frame).unwrap();
    }

    /// The next message of a channel. Pings before it are answered, as a browser does.
    fn message(&mut self, wanted: u8) -> Vec<u8> {
        loop {
            let mut head = [0; 2];
            self.0.read_exact(&mut head).unwrap();
            let len = match head[1] {
                126 => { let mut n = [0; 2]; self.0.read_exact(&mut n).unwrap(); u16::from_be_bytes(n).into() }
                127 => { let mut n = [0; 8]; self.0.read_exact(&mut n).unwrap(); u64::from_be_bytes(n) as usize }
                n => n.into(),
            };
            let mut bytes = vec![0; len];
            self.0.read_exact(&mut bytes).unwrap();
            match head[0] {
                0x82 if bytes.remove(0) == wanted => return bytes,
                0x89 => self.frame(0x8a, &bytes),
                _ => {}
            }
        }
    }
}

/// The remote of a duck, served in the clear at a free port without a bundle.
fn remote(name: &str) -> (WebRemote, WebServer) {
    let dir = std::env::temp_dir().join(format!("makepad-duck-remote-{name}-{}", std::process::id()));
    let driver = Arc::new(NoCompiler { workspace: None, mode: "", why: "" });
    let builder = BundleBuilder::new(&SPEC, dir.clone(), Arc::new(|_| {}), driver, false);
    let host = BundleHost::new("Duck", BundleStore::with_dirs(&SPEC, vec![dir]), builder);
    let remote = WebRemote::with_host(Ports { https: 0, http: 0 }, host.clone()).unwrap();
    let server = WebServer::start(host, remote.browsers(), SOCKET, 0).unwrap();
    (remote, server)
}

/// Waits for what comes from another thread.
fn until<T>(mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(found) = look() { return found; }
        assert!(Instant::now() < end, "it did not come");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_browser_hears_of_the_duck_and_drives_it_until_it_leaves() {
    let (mut remote, server) = remote("drive");
    assert!(remote.tell_about(&About { servos: vec!["Beak".into()], ..Default::default() }));
    remote.tell(Told { telemetry: Telemetry { link: Link::Sim, can_drive: true, volts: Some(7.9), ..Default::default() }, session: None });
    let mut page = Page::open(server.port());
    assert!(matches!(Reply::parse(&page.message(LINES)), Some(Reply::About(about)) if about.servos == ["Beak"]));
    until(|| (remote.viewers() == 1).then_some(()));
    remote.show(Picture { width: 1280, height: 720, rgba: [200, 40, 40, 255].repeat(1280 * 720) });
    let (told, jpeg) = loop {
        let bytes = page.message(LIVE);
        let (json, jpeg) = split_live(&bytes).unwrap();
        if !jpeg.is_empty() { break (Telemetry::parse(json).unwrap(), jpeg.to_vec()); }
    };
    assert_eq!((told.link, told.volts), (Link::Sim, Some(7.9)));
    let picture = makepad_widgets::image_cache::decode_image_from_data(&jpeg).unwrap();
    assert_eq!((picture.width, picture.height), (640, 360));
    page.line(&Command::Ping(7).line());
    assert_eq!(Reply::parse(&page.message(LINES)), Some(Reply::Pong(7)));

    page.line("{\"t\":\"drive\",\"x\":\"fast\"}");
    page.line("nonsense");
    page.line(r#"{"t":"drive","x":5,"y":0,"w":0}"#);
    let (mut drive, mut asked) = (WebDrive::default(), Vec::new());
    until(|| { remote.take_asked(false, &mut asked); (!asked.is_empty()).then_some(()) });
    let Asked { viewer, at, what: What::Do(Command::Drive(shares)) } = asked.remove(0) else { panic!("something else came first") };
    assert!(drive.hear(viewer, shares, at));
    assert_eq!(drive.step(at).map(|(shares, _)| shares), Some([1., 0., 0.]), "no faster than full sticks");
    // Its page is closed: the duck stands still at once.
    drop(page);
    until(|| { remote.take_asked(false, &mut asked); asked.iter().any(|asked| matches!(asked.what, What::Gone)).then_some(()) });
    drive.leave(viewer);
    assert_eq!(drive.step(at + TICK).map(|(shares, _)| shares), Some([0.; 3]));
    assert_eq!(drive.step(at + TICK), None);
    until(|| (remote.viewers() == 0).then_some(()));
}

#[test]
fn a_stop_counts_before_all_that_was_asked_for() {
    let (remote, server) = remote("stop");
    let mut page = Page::open(server.port());
    for command in [Command::Goto([1., 1.]), Command::Estop, Command::Say("ouch".into())] { page.line(&command.line()); }
    let mut asked = Vec::new();
    until(|| { asked.extend(remote.asked.try_iter()); (asked.len() == 3).then_some(()) });
    assert!(remote.take_stop() && !remote.take_stop());
    remote.take_asked(true, &mut asked);
    assert!(matches!(&asked[..], [Asked { what: What::Do(Command::Say(text)), .. }] if text == "ouch"));
    // One that found no room in the channel came after all that is in it.
    remote.take_asked(true, &mut asked);
    assert!(asked.is_empty());
}

#[test]
fn a_silent_stick_ends_after_half_a_second() {
    let (start, mut drive) = (Instant::now(), WebDrive::default());
    let after = |ms| start + Duration::from_millis(ms);
    assert!(drive.step(start).is_none());
    assert!(drive.hear(1, [0.5, 0., 0.], start));
    assert_eq!(drive.step(after(10)), Some(([0.5, 0., 0.], start)));
    assert_eq!(drive.step(after(20)), None, "each word once: the duck counts its age");
    assert_eq!(drive.step(after(DEADMAN_MS - 1)), None);
    assert!(drive.is_held());
    assert_eq!(drive.step(after(DEADMAN_MS)), Some(([0.; 3], after(DEADMAN_MS))));
    assert!(!drive.is_held() && drive.step(after(DEADMAN_MS + 1)).is_none());
    // One that waited too long for the screen moves nothing any more.
    assert!(drive.hear(1, [1., 0., 0.], after(1000)));
    assert_eq!(drive.step(after(1000 + DEADMAN_MS)), None);
}

#[test]
fn one_drives_at_a_time_and_a_stop_makes_everybody_let_go() {
    let (start, mut drive) = (Instant::now(), WebDrive::default());
    let after = |ms| start + Duration::from_millis(ms);
    assert!(drive.hear(1, [1., 0., 0.], start) && !drive.hear(2, [0., 0., 1.], after(50)) && drive.hear(2, [0.; 3], after(60)));
    assert_eq!(drive.step(after(70)).unwrap().0, [1., 0., 0.]);
    assert!(drive.stop() && !drive.stop());
    for ms in (100..900).step_by(50) {
        drive.hear(1, [1., 0., 0.], after(ms));
        assert_eq!(drive.step(after(ms)), None, "its stick is still held");
    }
    drive.hear(1, [0.; 3], after(900));
    drive.hear(1, [1., 0., 0.], after(950));
    assert!(drive.step(after(950)).is_some());
    drive.stop();
    // After a stop the remote itself falls silent, and says nothing of the letting go.
    drive.hear(1, [0., 1., 0.], after(1400));
    assert!(drive.step(after(1400)).is_some());
}

#[test]
fn the_page_and_its_socket_are_where_they_belong() {
    let (_remote, server) = remote("routes");
    let port = server.port();
    let status = |path: &str, more: &str| ask(port, path, more).1.split(' ').nth(1).map(String::from).unwrap();
    assert_eq!(status("/", ""), "200");
    assert_eq!(status("/wasm/status", ""), "200");
    assert_ne!(status("/wasm/bundle.mtwb", ""), "200", "nothing was built");
    assert_eq!(status("/../Cargo.toml", ""), "400");
    assert_eq!(status("/Cargo.toml", ""), "404");
    assert_eq!(status("/ws/other", UPGRADE), "404");
    assert_eq!(status("/ws/duck", &format!("Origin: http://example.org\r\n{UPGRADE}")), "403", "another page's script");
}

#[test]
fn the_ports_come_from_the_options_before_the_environment() {
    let chosen = |args: &str, http: Option<&str>| {
        let args: Vec<String> = args.split_whitespace().map(str::to_owned).collect();
        Ports::chosen(&args, |name| http.filter(|_| name == "MAKEPAD_DUCK_WEB_PORT").map(str::to_owned)).map(|(ports, serves)| (ports.https, ports.http, serves))
    };
    for (args, http, expected) in [
        ("", None, (8448, 8088, false)),
        ("--remote-port 9000", Some("81"), (8448, 9000, true)),
        ("", Some("81"), (8448, 81, true)),
        ("--remote-tls-port=0", None, (0, 8088, true)),
        ("--remote-port=0", None, (0, 0, false)),
        ("", Some("0"), (0, 0, false)),
        ("--remote-port 0 --remote-tls-port 9443", None, (9443, 0, true)),
    ] {
        assert_eq!(chosen(args, http), Ok(expected), "{args}");
    }
    assert!(chosen("--remote-port", None).is_err() && chosen("--remote-port=99999", None).is_err());
}

/// Whatever the remote is made of starts a new build, and the rest of the duck does not.
#[test]
fn the_bundle_is_of_the_remote_s_sources() {
    let root = workspace().expect("the test runs in the checkout");
    let print = || SourceFingerprintCache::new(&SPEC, None).compute_now(&root).unwrap();
    assert_eq!(print(), print());
    for spec in [&SPEC, &THREADS] {
        assert_eq!((spec.package, spec.wasm_path, spec.format), ("makepad-app-duck-remote", "duck_remote.wasm", "duck-remote-1"));
        assert!(matches!(spec.inputs, [FingerprintInput::Closure { dir: "apps/apps/duck/remote" }]));
    }
    assert_ne!(SPEC.stem, THREADS.stem);
}

#[test]
fn a_picture_is_made_small_enough() {
    let mut small = Vec::new();
    let decode = |jpeg: Option<Vec<u8>>| makepad_widgets::image_cache::decode_image_from_data(&jpeg.unwrap()).map(|picture| (picture.width, picture.height)).unwrap();
    assert_eq!(decode(encode(&[90; 1920 * 1080 * 3], 3, 1920, 1080, &mut small)), (640, 360));
    assert_eq!(decode(encode(&[90; 320 * 240 * 4], 4, 320, 240, &mut small)), (320, 240));
    assert!(encode(&[90; 11], 3, 2, 2, &mut small).is_none() && encode(&[], 3, 0, 0, &mut small).is_none());
}

#[test]
fn a_host_name_is_known_by_its_first_label() {
    assert_eq!(local_name("Duck-Desk.example.org\n").as_deref(), Some("duck-desk.local"));
    assert_eq!([local_name(""), local_name("two words"), local_name("a;b")], [None, None, None]);
}
