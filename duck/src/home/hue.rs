//! Philips Hue: the bridge in the house, spoken to directly and by nobody else. Its address comes from the
//! operator and is one of a home network; its key is in `hue.json` and nowhere else.
use super::store::{self, DEPTH, MOST_BYTES};
use super::{Backend, DeviceKind, Grant, HomeBackend, HomeDevice, HomeEvent, Pairing, Want};
use makepad_strict_json::{obj, parse_depth, s, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FILE: &str = "hue.json";
const CONNECT: Duration = Duration::from_secs(1);
/// For one whole request, however slowly it comes.
const ANSWER: Duration = Duration::from_secs(3);
/// Lights are switched on the wall, too.
const LOOK_EVERY: Duration = Duration::from_secs(20);
const NOT_REACHED: &str = "I cannot reach the Hue bridge.";
const NO_ADDRESS: &str = "Enter the Hue bridge's address first.";
const PAIR_FIRST: &str = "The Hue bridge does not know me yet. Press its button, then Pair.";

/// The bridge's word for whom it obeys. It is never shown.
#[derive(Clone, PartialEq)]
struct Key(String);

impl Key {
    /// It becomes part of a path.
    fn read(text: &str) -> Option<Self> {
        ((8..=128).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))).then(|| Self(text.into()))
    }
}

struct Group {
    path: String,
    /// The lights' ids, sorted.
    lights: Vec<String>,
}

pub struct PhilipsHueBackend {
    dir: PathBuf,
    at: Option<SocketAddr>,
    key: Option<Key>,
    /// The operator's own names for lights and rooms: as the bridge has them, and as they are said.
    aliases: Vec<(String, String)>,
    devices: Vec<HomeDevice>,
    groups: Vec<Group>,
}

/// An address inside a home, on the port for plain requests.
fn read_address(text: &str) -> Result<SocketAddr, String> {
    let ip: IpAddr = text.trim().parse().map_err(|_| "Enter the bridge's address as numbers, as the Hue app shows it.".to_string())?;
    let is_near = match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    if is_near { Ok(SocketAddr::new(ip, 80)) } else { Err("That address is not in this home's network.".into()) }
}

/// A name from outside, fit to show and to say.
fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().to_string()
}

impl PhilipsHueBackend {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, at: None, key: None, aliases: Vec::new(), devices: Vec::new(), groups: Vec::new() }
    }

    fn save(&self) -> Result<(), String> {
        let mut pairs = Vec::new();
        if let Some(at) = self.at {
            pairs.push(("bridge_ip", s(at.ip().to_string())));
        }
        if let Some(Key(key)) = &self.key {
            pairs.push(("app_key", s(key.as_str())));
        }
        if !self.aliases.is_empty() {
            pairs.push(("aliases", obj(self.aliases.iter().map(|(of, name)| (of.as_str(), s(name.as_str()))).collect())));
        }
        store::save(&self.dir, FILE, &obj(pairs).to_json()).map_err(|why| format!("I could not keep the Hue bridge's settings: {why}"))
    }

    fn called(&self, name: &str) -> String {
        self.aliases.iter().find(|(of, _)| of.eq_ignore_ascii_case(name)).map_or_else(|| clean(name), |(_, alias)| clean(alias))
    }

    /// Asks the bridge as one it knows.
    fn ask(&self, method: &str, path: &str, body: &str) -> Result<Value, String> {
        let at = self.at.ok_or(NO_ADDRESS)?;
        let Key(key) = self.key.as_ref().ok_or(PAIR_FIRST)?;
        let answer = request(at, method, &format!("/api/{key}/{path}"), body)?;
        match refusal(&answer, self.key.as_ref()) {
            None => Ok(answer),
            Some((1, _)) => Err(PAIR_FIRST.into()),
            Some((_, why)) => Err(format!("The Hue bridge says: {why}.")),
        }
    }

    fn told(&self, want: &Want, kind: DeviceKind) -> String {
        let mut pairs = vec![("on", Value::Bool(want.on))];
        if want.on {
            if let Some(level) = want.level {
                pairs.push(("bri", Value::Int((level * 254.).round().clamp(1., 254.) as i64)));
            }
            match (want.color, kind) {
                (Some(rgb), DeviceKind::Color) => {
                    let (hue, saturation) = hue_of(rgb);
                    pairs.extend([("hue", Value::Int(hue.into())), ("sat", Value::Int(saturation.into()))]);
                }
                (Some([r, _, b]), DeviceKind::White) => {
                    let warmth = 1. - f32::from(b) / f32::from(r.max(b).max(1));
                    pairs.push(("ct", Value::Int((153. + warmth * 347.) as i64)));
                }
                _ => {}
            }
        }
        obj(pairs).to_json()
    }
}

/// The bridge's numbers for a colour: around the wheel in 65536 steps, and away from white in 254.
fn hue_of(rgb: [u8; 3]) -> (u16, u8) {
    let [r, g, b] = rgb.map(f32::from);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    if range == 0. {
        return (0, 0);
    }
    let sixth = if most == r { ((g - b) / range).rem_euclid(6.) } else if most == g { (b - r) / range + 2. } else { (r - g) / range + 4. };
    ((sixth / 6. * 65535.) as u16, (range / most * 254.) as u8)
}

fn rgb_of(hue: i64, saturation: i64) -> [u8; 3] {
    let (sixth, saturation) = (hue.clamp(0, 65535) as f32 / 65535. * 6., saturation.clamp(0, 254) as f32 / 254.);
    [5f32, 3., 1.].map(|n| {
        let k = (n + sixth).rem_euclid(6.);
        ((1. - saturation * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u8
    })
}

/// The first error in an answer: its number and what the bridge says about it. It repeats the path it was
/// asked for, so the key is taken out, before anything is cut off.
fn refusal(answer: &Value, key: Option<&Key>) -> Option<(i64, String)> {
    let error = answer.as_arr()?.iter().find_map(|one| one.get("error"))?;
    let why = error.get("description").and_then(Value::as_str).unwrap_or("no");
    let why = key.map_or(why.into(), |Key(key)| why.replace(key.as_str(), "…"));
    Some((error.get("type").and_then(Value::as_i64).unwrap_or(0), clean(&why)))
}

/// A light's or a group's number, which becomes part of a path.
fn is_number(id: &str) -> bool {
    !id.is_empty() && id.len() < 8 && id.bytes().all(|b| b.is_ascii_digit())
}

/// As a request names whom it is for.
fn host(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    }
}

/// One request to the bridge. Nothing of it is in an error: the path holds the key.
fn request(at: SocketAddr, method: &str, path: &str, body: &str) -> Result<Value, String> {
    let until = Instant::now() + ANSWER;
    let lost = |_| NOT_REACHED.to_string();
    let mut stream = TcpStream::connect_timeout(&at, CONNECT).map_err(lost)?;
    stream.set_write_timeout(Some(ANSWER)).map_err(lost)?;
    let head = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", host(at.ip()), body.len());
    stream.write_all((head + body).as_bytes()).map_err(lost)?;
    let (mut answer, mut part) = (Vec::new(), [0; 16 << 10]);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("The Hue bridge takes too long to answer.".into());
        }
        stream.set_read_timeout(Some(left)).map_err(lost)?;
        let len = stream.read(&mut part).map_err(|_| "The Hue bridge takes too long to answer.".to_string())?;
        answer.extend_from_slice(&part[..len]);
        if answer.len() as u64 > MOST_BYTES {
            return Err("What answers there is no Hue bridge.".into());
        }
        if len == 0 || whole(&answer).is_some() {
            break;
        }
    }
    let body = body_of(&answer).ok_or("What answers there is no Hue bridge.")?;
    parse_depth(&body, DEPTH).map_err(|_| "I do not understand the Hue bridge.".into())
}

/// Where the body begins, its length if that is told, and whether it comes in chunks.
fn head_of(answer: &[u8]) -> Option<(usize, Option<usize>, bool)> {
    let at = answer.windows(4).position(|bytes| bytes == b"\r\n\r\n")? + 4;
    let (mut len, mut chunks) = (None, false);
    for line in std::str::from_utf8(&answer[..at]).ok()?.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else { continue };
        if name.eq_ignore_ascii_case("content-length") {
            len = value.trim().parse().ok();
        }
        chunks |= name.eq_ignore_ascii_case("transfer-encoding") && value.trim().eq_ignore_ascii_case("chunked");
    }
    Some((at, len, chunks))
}

/// `Some` once nothing more is to come.
fn whole(answer: &[u8]) -> Option<()> {
    let (at, len, chunks) = head_of(answer)?;
    let is_whole = if chunks { walk(&answer[at..], |_| ()) != Some(false) } else { answer.len() - at >= len? };
    is_whole.then_some(())
}

/// Goes from chunk to chunk by their lengths. Whether the last one is there, or `None` if these are no chunks.
fn walk<'a>(mut rest: &'a [u8], mut each: impl FnMut(&'a [u8])) -> Option<bool> {
    loop {
        let Some(end) = rest.windows(2).position(|bytes| bytes == b"\r\n") else { return Some(false) };
        let size = std::str::from_utf8(&rest[..end]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        if size == 0 {
            // Lines may follow it, up to an empty one.
            return Some(rest[end..].windows(4).any(|bytes| bytes == b"\r\n\r\n"));
        }
        rest = &rest[end + 2..];
        let next = size.checked_add(2)?;
        if rest.len() < next {
            return Some(false);
        }
        if &rest[size..next] != b"\r\n" {
            return None;
        }
        each(&rest[..size]);
        rest = &rest[next..];
    }
}

fn body_of(answer: &[u8]) -> Option<Vec<u8>> {
    let (at, len, chunks) = head_of(answer)?;
    if !answer.starts_with(b"HTTP/1.") || answer.get(8..12)? != b" 200" {
        return None;
    }
    let rest = &answer[at..];
    if !chunks {
        return rest.get(..len.unwrap_or(rest.len())).map(<[u8]>::to_vec);
    }
    let mut out = Vec::new();
    walk(rest, |chunk| out.extend_from_slice(chunk))?.then_some(out)
}

impl HomeBackend for PhilipsHueBackend {
    fn backend(&self) -> Backend {
        Backend::Hue
    }

    fn load(&mut self, known: Vec<HomeDevice>) -> bool {
        // The file is no better than the bridge: its numbers become part of a path, too.
        self.devices = known.into_iter().filter(|device| device.id.strip_prefix("hue:").is_some_and(is_number)).collect();
        self.key = None;
        let Ok(Some(kept)) = store::read(&self.dir, FILE) else { return false };
        let text = |key: &str| kept.get(key).and_then(Value::as_str);
        self.at = text("bridge_ip").and_then(|ip| read_address(ip).ok());
        self.key = text("app_key").and_then(Key::read);
        if let Some(Value::Obj(aliases)) = kept.get("aliases") {
            self.aliases = aliases.iter().filter_map(|(of, name)| Some((of.clone(), name.as_str()?.to_string()))).collect();
        }
        self.at.is_some() && self.key.is_some()
    }

    fn refresh(&mut self) -> Result<(), String> {
        // Not set up yet: that is no trouble.
        if self.at.is_none() || self.key.is_none() {
            return Ok(());
        }
        let (lights, groups) = (self.ask("GET", "lights", "")?, self.ask("GET", "groups", "")?);
        let (Value::Obj(lights), Value::Obj(groups)) = (lights, groups) else { return Err("I do not understand the Hue bridge.".into()) };
        let members = |group: &Value| -> Vec<String> {
            let mut of: Vec<_> = group.get("lights").and_then(Value::as_arr).unwrap_or_default().iter().filter_map(Value::as_str).map(|id| format!("hue:{id}")).collect();
            of.sort();
            of
        };
        self.devices.clear();
        for (id, light) in lights.iter().filter(|(id, _)| is_number(id)) {
            let id = format!("hue:{id}");
            let state = |key: &str| light.get("state").and_then(|state| state.get(key));
            let number = |key: &str| state(key).and_then(Value::as_i64);
            let kind = match (number("hue"), number("ct"), number("bri")) {
                (Some(_), ..) => DeviceKind::Color,
                (_, Some(_), _) => DeviceKind::White,
                (.., Some(_)) => DeviceKind::Dimmer,
                _ => DeviceKind::Switch,
            };
            let room = groups.iter().find(|(_, group)| group.get("type").and_then(Value::as_str) == Some("Room") && members(group).contains(&id));
            self.devices.push(HomeDevice {
                name: self.called(light.get("name").and_then(Value::as_str).unwrap_or("Light")),
                room: room.and_then(|(_, group)| group.get("name")?.as_str()).map_or(String::new(), |name| self.called(name)),
                kind,
                is_on: state("on").and_then(Value::as_bool).unwrap_or(false),
                level: number("bri").map_or(1., |bri| bri.clamp(1, 254) as f32 / 254.),
                color: number("hue").zip(number("sat")).map(|(hue, saturation)| rgb_of(hue, saturation)),
                backend: Backend::Hue,
                id,
            });
        }
        self.groups = groups.iter().filter(|(id, _)| is_number(id)).map(|(id, group)| Group { path: format!("groups/{id}/action"), lights: members(group) }).collect();
        let mut all: Vec<_> = self.devices.iter().map(|device| device.id.clone()).collect();
        all.sort();
        // The bridge's own group of everything, which it does not list.
        self.groups.push(Group { path: "groups/0/action".into(), lights: all });
        Ok(())
    }

    fn refresh_every(&self) -> Option<Duration> {
        Some(LOOK_EVERY)
    }

    /// Lights that all become the same and are one group are switched with one request, at one moment. Where that
    /// fails, and for all others, each is told by itself: one that does not obey leaves no other one as it was.
    fn apply(&mut self, wants: &[Want], _: &mut Vec<HomeEvent>) -> Result<(), String> {
        let kind = |id: &str| self.devices.iter().find(|device| device.id == id).map(|device| device.kind);
        let Some(first) = wants.first() else { return Ok(()) };
        let is_alike = |want: &Want| (want.on, want.level, want.color) == (first.on, first.level, first.color) && (first.color.is_none() || kind(&want.id) == kind(&first.id));
        let mut ids: Vec<_> = wants.iter().map(|want| want.id.clone()).collect();
        ids.sort();
        let group = self.groups.iter().find(|group| wants.len() > 1 && group.lights == ids && wants.iter().all(is_alike));
        let by_one = group.is_none_or(|group| self.ask("PUT", &group.path, &self.told(first, kind(&first.id).unwrap_or(DeviceKind::Switch))).is_err());
        let mut failed: Vec<(String, String)> = Vec::new();
        for want in wants {
            // One that is gone meanwhile.
            let Some(i) = self.devices.iter().position(|device| device.id == want.id) else { continue };
            if by_one {
                let told = self.ask("PUT", &format!("lights/{}/state", want.id.trim_start_matches("hue:")), &self.told(want, self.devices[i].kind));
                if let Err(why) = told {
                    match failed.iter_mut().find(|(_, known)| *known == why) {
                        Some((names, _)) => *names += &format!(", {}", self.devices[i].name),
                        None => failed.push((self.devices[i].name.clone(), why)),
                    }
                    continue;
                }
            }
            want.put(&mut self.devices[i]);
        }
        if failed.is_empty() {
            return Ok(());
        }
        Err(failed.into_iter().map(|(names, why)| format!("{names}: {why}")).collect::<Vec<_>>().join(" "))
    }

    fn devices(&self) -> &[HomeDevice] {
        &self.devices
    }

    fn status(&self) -> String {
        match (self.at, &self.key) {
            (None, _) => "Enter the bridge's address".into(),
            (_, None) => "Press the bridge's button, then Pair".into(),
            _ => format!("{} lights", self.devices.len()),
        }
    }

    fn address(&self) -> String {
        self.at.map_or(String::new(), |at| at.ip().to_string())
    }

    /// The key is for the bridge before, and is not shown to another.
    fn set_address(&mut self, address: &str) -> Result<(), String> {
        let at = read_address(address)?;
        if self.at != Some(at) {
            (self.at, self.key) = (Some(at), None);
            self.devices.clear();
            self.groups.clear();
        }
        self.save()
    }

    fn pair(&mut self) -> Pairing {
        const PRESS: i64 = 101;
        let Some(at) = self.at else { return Pairing::Fails(NO_ADDRESS.into()) };
        let answer = match request(at, "POST", "/api", r#"{"devicetype":"makepad_duck#elvis"}"#) {
            Ok(answer) => answer,
            Err(why) => return Pairing::Fails(why),
        };
        match refusal(&answer, self.key.as_ref()) {
            Some((PRESS, _)) => return Pairing::Waits,
            Some((_, why)) => return Pairing::Fails(format!("The Hue bridge says: {why}.")),
            None => {}
        }
        match answer.as_arr().and_then(|all| all.iter().find_map(|one| Key::read(one.get("success")?.get("username")?.as_str()?))) {
            Some(Key(key)) => Pairing::Done(Grant(key)),
            None => Pairing::Fails("I do not understand the Hue bridge.".into()),
        }
    }

    fn accept(&mut self, Grant(key): Grant) {
        self.key = Some(Key(key));
    }

    fn keep(&mut self) -> Result<(), String> {
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A bridge on this computer that answers one request after the other and keeps what it was asked.
    fn bridge(answers: Vec<String>) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let (listener, asked) = (TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(Mutex::new(Vec::new())));
        let (at, keeps) = (listener.local_addr().unwrap(), asked.clone());
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let (mut request, mut part) = (Vec::new(), [0; 4096]);
                while whole(&request).is_none() {
                    let len = stream.read(&mut part).unwrap();
                    request.extend_from_slice(&part[..len]);
                }
                let text = String::from_utf8(request).unwrap();
                let (head, body) = text.split_once("\r\n\r\n").unwrap();
                keeps.lock().unwrap().push(format!("{} {body}", head.lines().next().unwrap().trim_end_matches(" HTTP/1.1")).trim().to_string());
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (at, asked)
    }

    fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    fn chunked(body: &str) -> String {
        let (a, b) = body.split_at(body.len() / 2);
        format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:X};x=1\r\n{b}\r\n0\r\n\r\n", a.len(), b.len())
    }

    const LIGHTS: &str = r#"{"1":{"name":"Desk lamp","state":{"on":true,"bri":127,"hue":0,"sat":254}},"2":{"name":"Ceiling","state":{"on":false,"bri":254,"ct":300}},"7":{"name":"Plug","state":{"on":true}},"../x":{"name":"Evil","state":{"on":true}}}"#;
    const GROUPS: &str = r#"{"1":{"name":"Office","type":"Room","lights":["2","1"]},"2":{"name":"Zone","type":"Zone","lights":["7"]}}"#;

    fn dir(name: &str) -> PathBuf {
        super::super::tests::folder(name)
    }

    fn paired(name: &str, at: SocketAddr) -> PhilipsHueBackend {
        PhilipsHueBackend { at: Some(at), key: Key::read("a-secret-key"), aliases: vec![("Office".into(), "Study".into())], ..PhilipsHueBackend::new(dir(name)) }
    }

    fn want(id: &str, on: bool, level: Option<f32>, color: Option<[u8; 3]>) -> Want {
        Want { id: id.into(), on, level, color }
    }

    #[test]
    fn the_lights_are_found_in_their_rooms_and_switched_together_where_they_can_be() {
        let done = || ok(r#"[{"success":{}}]"#);
        let (at, asked) = bridge(vec![ok(LIGHTS), chunked(GROUPS), done(), done(), done(), done()]);
        let mut hue = paired("hue-rooms", at);
        hue.refresh().unwrap();
        let seen: Vec<_> = hue.devices.iter().map(|d| (d.id.as_str(), d.room.as_str(), d.kind, d.is_on)).collect();
        assert_eq!(seen, [("hue:1", "Study", DeviceKind::Color, true), ("hue:2", "Study", DeviceKind::White, false), ("hue:7", "", DeviceKind::Switch, true)]);
        assert_eq!((hue.devices[0].level, hue.devices[0].color), (0.5, Some([255, 0, 0])));
        let mut out = Vec::new();
        hue.apply(&["hue:7", "hue:1", "hue:2"].map(|id| want(id, false, None, None)), &mut out).unwrap();
        hue.apply(&["hue:1", "hue:2"].map(|id| want(id, true, Some(0.5), None)), &mut out).unwrap();
        // Of another kind each is told in its own numbers.
        hue.apply(&["hue:1", "hue:2"].map(|id| want(id, true, Some(1.), Some([0, 0, 255]))), &mut out).unwrap();
        assert_eq!(asked.lock().unwrap()[2..], [
            r#"PUT /api/a-secret-key/groups/0/action {"on":false}"#,
            r#"PUT /api/a-secret-key/groups/1/action {"on":true,"bri":127}"#,
            r#"PUT /api/a-secret-key/lights/1/state {"on":true,"bri":254,"hue":43690,"sat":254}"#,
            r#"PUT /api/a-secret-key/lights/2/state {"on":true,"bri":254,"ct":153}"#,
        ]);
        assert!(hue.devices[1].is_on && !hue.devices[2].is_on);
    }

    #[test]
    fn one_light_that_does_not_obey_leaves_no_other_one_on() {
        let (done, away) = (|| ok(r#"[{"success":{}}]"#), || ok(r#"[{"error":{"type":201,"address":"","description":"device is set to off"}}]"#));
        // Two that are no group, then a group that fails and with it one of its lights, then all of them fail.
        let (at, asked) = bridge(vec![ok(LIGHTS), ok(GROUPS), away(), done(), away(), done(), away(), away(), away()]);
        let mut hue = paired("hue-fails", at);
        hue.refresh().unwrap();
        let off = |ids: &[&str]| ids.iter().map(|id| want(id, false, None, None)).collect::<Vec<_>>();
        let (on, mut out) = (|hue: &PhilipsHueBackend| [0, 1, 2].map(|i| hue.devices[i].is_on), Vec::new());
        let why = hue.apply(&off(&["hue:1", "hue:7"]), &mut out).unwrap_err();
        assert!(why.contains("Desk lamp") && why.contains("device is set to off") && !why.contains("Plug"), "{why}");
        assert_eq!((on(&hue), asked.lock().unwrap()[2..].to_vec()), ([true, false, false], ["1", "7"].map(|id| format!(r#"PUT /api/a-secret-key/lights/{id}/state {{"on":false}}"#)).to_vec()));
        (hue.devices[1].is_on, hue.devices[2].is_on) = (true, true);
        let why = hue.apply(&off(&["hue:2", "hue:1"]), &mut out).unwrap_err();
        assert!(!why.contains("Ceiling") && why.contains("Desk lamp"), "{why}");
        assert_eq!((on(&hue), asked.lock().unwrap().len()), ([true, false, true], 7));
        let why = hue.apply(&off(&["hue:7", "hue:1"]), &mut out).unwrap_err();
        assert_eq!((why.matches("device is set to off").count(), why.contains("Plug, Desk lamp")), (1, true), "{why}");
    }

    #[test]
    fn pairing_waits_for_the_button_and_keeps_the_key_for_the_operator_alone() {
        let (at, asked) = bridge(vec![ok(r#"[{"error":{"type":101,"address":"","description":"link button not pressed"}}]"#), ok(r#"[{"success":{"username":"a-secret-key"}}]"#)]);
        let mut hue = PhilipsHueBackend { at: Some(at), ..PhilipsHueBackend::new(dir("hue-pair")) };
        assert!(matches!(hue.pair(), Pairing::Waits));
        let Pairing::Done(grant) = hue.pair() else { panic!("not paired") };
        assert!(hue.key.is_none() && !hue.dir.exists(), "nothing is kept before it is accepted");
        hue.accept(grant);
        assert!(hue.key.is_some() && !hue.dir.exists());
        hue.keep().unwrap();
        // Another pairing that is called off leaves the one before.
        hue.accept(Grant("another-key".into()));
        hue.load(Vec::new());
        (hue.key, hue.at) = (hue.key.filter(|Key(key)| key == "a-secret-key"), Some(at));
        assert!(hue.key.is_some() && std::fs::read_to_string(hue.dir.join(FILE)).unwrap().contains("a-secret-key"));
        assert_eq!(asked.lock().unwrap()[0], r#"POST /api {"devicetype":"makepad_duck#elvis"}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let rights = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((rights(&hue.dir), rights(&hue.dir.join(FILE))), (0o700, 0o600));
        }
        // This test's bridge is on this computer, which is not taken from a file; nor is a key for another.
        let mut again = PhilipsHueBackend::new(hue.dir.clone());
        assert!(!again.load(Vec::new()) && again.at.is_none() && again.key == hue.key);
        again.set_address("169.254.0.2").unwrap();
        assert!(again.key.is_none() && !std::fs::read_to_string(again.dir.join(FILE)).unwrap().contains("secret"));
        std::fs::remove_dir_all(&hue.dir).unwrap();
    }

    /// The home's own thread asks a real socket, which holds its answer back until the pairing was called off.
    #[test]
    fn a_pairing_called_off_while_the_bridge_answers_leaves_no_key_behind() {
        use super::super::tests::{begin, until};
        use std::sync::mpsc::channel;
        // Called off during the request for the key, during those for the lights, and not at all.
        for held in [Some(0), Some(1), Some(2), None] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let (at, folder) = (listener.local_addr().unwrap(), dir("hue-called-off"));
            let ((asked, asks), (go, goes)) = (channel(), channel::<()>());
            std::thread::spawn(move || {
                for answer in [r#"[{"success":{"username":"a-secret-key"}}]"#, LIGHTS, GROUPS] {
                    let Ok((mut stream, _)) = listener.accept() else { return };
                    let (mut request, mut part) = (Vec::new(), [0; 4096]);
                    while whole(&request).is_none() {
                        let len = stream.read(&mut part).unwrap();
                        request.extend_from_slice(&part[..len]);
                    }
                    if asked.send(()).is_err() || goes.recv().is_err() {
                        return;
                    }
                    let _ = stream.write_all(ok(answer).as_bytes());
                }
            });
            let text = || std::fs::read_to_string(folder.join(FILE)).unwrap_or_default();
            let hue = PhilipsHueBackend { at: Some(at), ..PhilipsHueBackend::new(folder.clone()) };
            let mut home = begin(vec![Box::new(hue)], &folder);
            home.pair_hue(None);
            for request in 0..3 {
                asks.recv_timeout(Duration::from_secs(10)).unwrap();
                assert!(!text().contains("a-secret-key"), "not before all is sure");
                if held == Some(request) {
                    home.set_enabled(Backend::Hue, false);
                }
                go.send(()).unwrap();
                if held == Some(0) {
                    break;
                }
            }
            if held.is_none() {
                until(&mut home, |_, events| events.contains(&HomeEvent::Paired(Backend::Hue, 3)));
                assert!(text().contains("a-secret-key") && home.view().is_enabled(Backend::Hue));
            } else {
                // The home's file is written after all that was asked for before.
                let events = until(&mut home, |_, _| store::load(&folder).is_ok_and(|stored| stored.enabled.contains(&(Backend::Hue, false))));
                assert!(!events.iter().any(|event| matches!(event, HomeEvent::Paired(..))), "{events:?}");
                assert!(!text().contains("a-secret-key"), "{}", text());
                assert!(!home.view().is_enabled(Backend::Hue) && !home.view().is_pairing);
            }
            drop(home);
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    #[test]
    fn a_strange_bridge_is_an_error_that_never_tells_the_key() {
        let endless = format!("HTTP/1.1 200 OK\r\n\r\n{}", "[".repeat(100));
        for (answer, says) in [
            (ok(r#"[{"error":{"type":1,"description":"unauthorized user"}}]"#), "does not know me"),
            (ok(r#"[{"error":{"type":7,"description":"/api/a\u0007 no"}}]"#), "/api/a no"),
            (ok(r#"[{"error":{"type":3,"description":"resource, /api/a-secret-key/lights, not available"}}]"#), "resource, /api/…/lights, not"),
            (ok(&format!(r#"[{{"error":{{"type":3,"description":"{}a-secret-key"}}}}]"#, "x".repeat(60))), "…"),
            (ok("{"), "understand"), (endless, "understand"), ("HTTP/1.1 500 No\r\n\r\n".into(), "no Hue bridge"), ("hello".into(), "no Hue bridge"), (String::new(), "no Hue bridge"),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n0\r\n\r\n".into(), "no Hue bridge"),
        ] {
            let (at, _) = bridge(vec![answer]);
            let why = paired("hue-strange", at).refresh().unwrap_err();
            assert!(why.contains(says) && !why.contains("secret"), "{why}");
        }
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(paired("hue-gone", gone).refresh().unwrap_err(), NOT_REACHED);
    }

    #[test]
    fn chunks_are_over_with_the_last_one_and_not_where_the_text_looks_like_it() {
        let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        // The first chunk holds what ends the last one.
        let all = format!("{head}7\r\n[0\r\n\r\n,\r\n2\r\n1]\r\n0\r\nA: b\r\n\r\n");
        for end in head.len()..all.len() {
            assert!(whole(&all.as_bytes()[..end]).is_none(), "{:?}", &all[..end]);
        }
        assert!(whole(all.as_bytes()).is_some());
        assert_eq!(body_of(all.as_bytes()).unwrap(), b"[0\r\n\r\n,1]");
        // What are no chunks is not waited for.
        let broken = format!("{head}x\r\n");
        assert!(whole(broken.as_bytes()).is_some() && body_of(broken.as_bytes()).is_none());
    }

    #[test]
    fn a_light_from_the_file_has_a_number_and_nothing_else() {
        let light = |id: &str| HomeDevice { id: id.into(), name: "Lamp".into(), room: String::new(), kind: DeviceKind::Dimmer, is_on: false, level: 1., color: None, backend: Backend::Hue };
        let mut hue = PhilipsHueBackend::new(dir("hue-file"));
        hue.load(["hue:1", "hue:../groups/0", "hue:", "hue:hue:2", "hue:3/x", "hue:12345678"].map(light).into());
        assert_eq!(hue.devices.iter().map(|device| device.id.as_str()).collect::<Vec<_>>(), ["hue:1"]);
    }

    #[test]
    fn only_an_address_of_a_home_is_taken() {
        assert_eq!([host("fd00::1".parse().unwrap()), host("192.0.2.7".parse().unwrap())], ["[fd00::1]", "192.0.2.7"]);
        for near in ["169.254.1.1", "fd00::1", "fe80::1"] {
            assert_eq!(read_address(near).unwrap().port(), 80, "{near}");
        }
        for far in ["", "bridge.local", "8.8.8.8", "127.0.0.1", "0.0.0.0", "172.32.0.1", "::1", "2001:db8::1", "169.254.1.1:80", "169.254.1.1/x"] {
            assert!(read_address(far).is_err(), "{far}");
        }
    }

    #[test]
    fn a_colour_survives_the_bridges_numbers() {
        for rgb in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 128, 0], [255, 0, 200], [255, 255, 255], [255, 200, 150]] {
            let (hue, saturation) = hue_of(rgb);
            let back = rgb_of(hue.into(), saturation.into());
            assert!(rgb.iter().zip(back).all(|(a, b)| a.abs_diff(b) <= 3), "{rgb:?} {back:?}");
        }
    }
}
