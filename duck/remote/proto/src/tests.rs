use super::*;

#[test]
fn every_command_survives_the_wire() {
    let mut commands = vec![
        Command::Drive([0.5, -1.0, 0.25]), Command::Head([0.1, -0.2, 0.3]), Command::Beak(0.5), Command::Lamp([255, 0, 7]), Command::Estop,
        Command::Say("Hi \"you\"\nthere, 🦆".into()), Command::Ask("What do you see?".into()),
        Command::Hue { room: None, switch: Switch::Off }, Command::Hue { room: Some("Living room".into()), switch: Switch::Toggle },
        Command::Scene("Movie Night".into()), Command::Goto([1.5, -2.25]), Command::Ping(u32::MAX),
    ];
    commands.extend(Stance::ALL.iter().map(|to| Command::Stance(*to)));
    commands.extend(Emote::ALL.iter().map(|is| Command::Emote(*is)));
    commands.extend(Idle::ALL.iter().map(|to| Command::Idle(*to)));
    for command in commands {
        assert_eq!(Command::parse(command.line().as_bytes()), Ok(command));
    }
}

#[test]
fn numbers_are_brought_into_range() {
    assert_eq!(Command::parse(br#"{"t":"drive","x":9,"y":-1e30,"w":0.5}"#), Ok(Command::Drive([1.0, -1.0, 0.5])));
    assert_eq!(Command::parse(br#"{"t":"head","pitch":-7,"yaw":7,"roll":7}"#), Ok(Command::Head([-HEAD_LIMITS[0], HEAD_LIMITS[1], HEAD_LIMITS[2]])));
    assert_eq!(Command::parse(br#"{"t":"beak","open":-3}"#), Ok(Command::Beak(0.0)));
    assert_eq!(Command::parse(br#"{"t":"lamp","rgb":[-1,300,12.4]}"#), Ok(Command::Lamp([0, 255, 12])));
    assert_eq!(Command::parse(br#"{"t":"goto","x":1000,"y":-1000}"#), Ok(Command::Goto([MAX_GOAL_M, -MAX_GOAL_M])));
    // No number of ours becomes one that JSON does not have.
    assert_eq!(Command::parse(Command::Drive([f32::NAN, f32::INFINITY, 1.0]).line().as_bytes()), Ok(Command::Drive([0.0, 0.0, 1.0])));
}

#[test]
fn whatever_is_not_exactly_a_command_is_refused() {
    for line in [
        &b""[..], b"{", b"[]", b"1", b"null", br#""estop""#, b"{}", br#"{"t":1}"#, br#"{"t":"fly"}"#, b"\xff\xfe",
        br#"{"t":"estop""#,
        br#"{"t":"estop"}x"#, br#"{"t":"estop","t":"estop"}"#, br#"{"t":"estop","x":1}"#,
        br#"{"t":"drive","x":1,"y":0}"#, br#"{"t":"drive","x":"1","y":0,"w":0}"#, br#"{"t":"drive","x":1e999,"y":0,"w":0}"#,
        br#"{"t":"drive","x":NaN,"y":0,"w":0}"#, br#"{"t":"drive","x":null,"y":0,"w":0}"#, br#"{"t":"drive","x":1,"y":0,"w":0,"v":9}"#,
        br#"{"t":"lamp","rgb":[1,2]}"#, br#"{"t":"stance","to":"fly"}"#, br#"{"t":"emote","is":"Quack"}"#, br#"{"t":"idle_toggle","to":true}"#,
        br#"{"t":"say","text":"  "}"#, br#"{"t":"say","text":"a\u0000b"}"#, br#"{"t":"hue"}"#, br#"{"t":"hue","to":"on","room":3}"#,
        br#"{"t":"hue","to":"on","scene":"Cozy"}"#, br#"{"t":"ping","id":-1}"#, br#"{"t":"ping","id":4294967296}"#,
    ] {
        assert!(Command::parse(line).is_err(), "{}", String::from_utf8_lossy(line));
    }
    assert!(Command::parse(Command::Say("é".repeat(MAX_TEXT)).line().as_bytes()).is_ok());
    assert!(Command::parse(Command::Say("é".repeat(MAX_TEXT + 1)).line().as_bytes()).is_err());
}

#[test]
fn telemetry_and_picture_travel_together() {
    let mut told = Telemetry {
        link: Link::Live, can_drive: true, stopped: true, mode: "Walking".into(), note: "Hot \"knee\"".into(), battery_pct: Some(81.5), volts: Some(7.9), soc_c: None,
        velocity: [0.1, -0.05, 0.8], top: [0.4, 0.3, 1.2], head_lean: Some([0.1, -0.2]), body_lean: None,
        servos: std::array::from_fn(|i| [i as f32 - 7.5, 30.0 + i as f32]), pose: Some([1.0, 2.0, -3.0]), goal: None, idle: Idle::Still,
    };
    let message = live(&told.json(), b"picture");
    let (json, picture) = split_live(&message).unwrap();
    assert_eq!((Telemetry::parse(json).as_ref(), picture), (Some(&told), &b"picture"[..]));
    assert_eq!(told.hottest(), Some((14, 44.0)));
    told = Telemetry::default();
    assert_eq!((Telemetry::parse(told.json().as_bytes()).as_ref(), told.hottest()), (Some(&told), None));
    assert!(split_live(&message[..3]).is_none() && split_live(&message[..20]).is_none() && Telemetry::parse(b"{}").is_none());
}

#[test]
fn replies_survive_the_wire() {
    let about = About { servos: vec!["left_hip".into()], rooms: vec![("Hall".into(), true), ("Attic".into(), false)], scenes: vec!["Cozy".into()] };
    for reply in [Reply::Pong(7), Reply::Answer("Two \"cats\"".into()), Reply::About(about), Reply::About(About::default())] {
        assert_eq!(Reply::parse(reply.line().as_bytes()), Some(reply));
    }
    assert!(Reply::parse(br#"{"t":"about","servos":[1],"rooms":[],"scenes":[]}"#).is_none());
}

#[test]
fn a_map_is_whole_or_none() {
    let map = Map { width: 3, height: 2, origin: [-1.0, 2.0], cell: 0.05, cells: vec![0, Map::color([0; 3]), Map::color([255; 3]), 3, 4, 5] };
    let bytes = map.bytes();
    assert_eq!(Map::parse(&bytes), Some(map.clone()));
    assert_eq!((Map::rgb(map.cells[2]), map.cells[1] != 0), ([255; 3], true));
    assert!((map.size()[0] - 0.15).abs() < 1e-6);
    assert!(Map::parse(&bytes[..bytes.len() - 1]).is_none() && Map::parse(&bytes[..9]).is_none());
    assert!(Map::parse(&Map { cell: 0.0, ..map }.bytes()).is_none());
}
