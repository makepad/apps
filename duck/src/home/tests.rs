use super::dmx::{ArtNetDmxBackend, Rig};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A folder of its own for one test, not made yet.
pub fn folder(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!("duck-home-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

type Told = Arc<Mutex<Vec<Vec<Want>>>>;

/// Lights that obey, and keep what they were told.
struct Bulbs {
    devices: Vec<HomeDevice>,
    told: Told,
    fails: bool,
}

fn bulb(id: &str, name: &str, room: &str, kind: DeviceKind) -> HomeDevice {
    HomeDevice { id: format!("hue:{id}"), name: name.into(), room: room.into(), kind, is_on: true, level: 0.8, color: None, backend: Backend::Hue }
}

impl HomeBackend for Bulbs {
    fn backend(&self) -> Backend {
        Backend::Hue
    }
    fn load(&mut self, _: Vec<HomeDevice>) -> bool {
        true
    }
    fn apply(&mut self, wants: &[Want], _: &mut Vec<HomeEvent>) -> Result<(), String> {
        if self.fails {
            return Err("no answer".into());
        }
        self.told.lock().unwrap().push(wants.to_vec());
        wants.iter().for_each(|want| self.devices.iter_mut().filter(|device| device.id == want.id).for_each(|device| want.put(device)));
        Ok(())
    }
    fn devices(&self) -> &[HomeDevice] {
        &self.devices
    }
    fn status(&self) -> String {
        "ready".into()
    }
}

/// A home with four bulbs and the duck; its thread ends with it.
fn home(name: &str, fails: bool) -> (Home, Told, PathBuf) {
    let (told, dir) = (Told::default(), folder(name));
    let devices = vec![bulb("1", "Desk Lamp", "Living Room", DeviceKind::Color), bulb("2", "Ceiling", "Living Room", DeviceKind::White), bulb("3", "Bed", "Bedroom", DeviceKind::Dimmer), bulb("4", "Fan plug", "", DeviceKind::Switch)];
    let backends: Vec<Box<dyn HomeBackend>> = vec![Box::new(Bulbs { devices, told: told.clone(), fails }), Box::new(elvis::ElvisEntityBackend::default())];
    (begin(backends, &dir), told, dir)
}

fn begin(backends: Vec<Box<dyn HomeBackend>>, dir: &std::path::Path) -> Home {
    let (mut home, ends) = Home::with(backends.iter().map(|backend| backend.backend()));
    let dir = dir.to_path_buf();
    std::thread::spawn(move || ends.run(dir, backends, Arc::new(|| {})));
    until(&mut home, |home, _| home.view.backends.iter().all(|view| !view.status.is_empty()));
    home
}

/// Lets it live until something is so, and gives the events meanwhile.
fn until(home: &mut Home, is_so: impl Fn(&Home, &[HomeEvent]) -> bool) -> Vec<HomeEvent> {
    let (mut events, began) = (Vec::new(), Instant::now());
    while !is_so(home, &events) {
        assert!(began.elapsed() < Duration::from_secs(20), "{events:?} {:?}", home.view);
        std::thread::sleep(Duration::from_millis(1));
        home.poll(&mut events);
    }
    events
}

fn said(home: &mut Home, words: &str) -> Result<String, String> {
    home.order(&understand(words).expect(words))
}

#[test]
fn an_order_is_shown_at_once_and_reaches_the_lights_it_names() {
    let (mut home, told, dir) = home("order", false);
    assert_eq!(home.view.rooms.iter().map(|room| (room.name.as_str(), &room.devices[..])).collect::<Vec<_>>(), [("Living Room", &[0, 1][..]), ("Bedroom", &[2])]);
    let on = |home: &Home| home.view.devices.iter().map(|device| device.is_on).collect::<Vec<_>>();
    assert_eq!(said(&mut home, "turn off the living room").unwrap(), "Living Room lights off!");
    assert_eq!(on(&home), [false, false, true, true, false], "before any light has answered");
    until(&mut home, |_, _| told.lock().unwrap().len() == 1);
    assert_eq!(told.lock().unwrap()[0].iter().map(|want| want.id.as_str()).collect::<Vec<_>>(), ["hue:1", "hue:2"], "together");
    assert_eq!(said(&mut home, "turn off the lights").unwrap(), "Lights off!");
    assert_eq!(on(&home), [false; 5]);
    assert_eq!(said(&mut home, "turn on the desk light").unwrap(), "Desk Lamp on!");
    assert_eq!(on(&home), [true, false, false, false, false]);
    // Those that are off stay so; and what has no colour is left alone.
    said(&mut home, "dim the lights").unwrap();
    assert!(on(&home) == [true, false, false, false, false] && (home.view.devices[0].level - 0.5).abs() < 1e-6);
    said(&mut home, "make the living room lights blue").unwrap();
    assert_eq!(home.view.devices.iter().map(|device| device.color.is_some()).collect::<Vec<_>>(), [true, true, false, false, true]);
    assert_eq!(home.order(&HomeOrder::Status).unwrap(), "On now: Desk Lamp, Ceiling.");
    assert!(said(&mut home, "turn on the garden lights").unwrap_err().contains("garden"));
    assert!(said(&mut home, "dim the fan plug light").is_err(), "it has no level");
    drop(home);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_scene_sets_all_lights_and_tells_the_duck() {
    let (mut home, _, dir) = home("scene", false);
    assert_eq!(said(&mut home, "movie night").unwrap(), "Movie night! Get the popcorn!");
    assert!(home.view.devices[..3].iter().all(|device| device.is_on && device.level == 0.1));
    until(&mut home, |_, events| events.contains(&HomeEvent::Elvis(ElvisOrder::ShowMovie("movie night".into()))));
    said(&mut home, "turn on your lamp").unwrap();
    until(&mut home, |_, events| events.contains(&HomeEvent::Elvis(ElvisOrder::Lamp([255; 3]))));
    home.order(&HomeOrder::Scene("all off".into())).unwrap();
    until(&mut home, |_, events| events.contains(&HomeEvent::Elvis(ElvisOrder::Lamp([0; 3]))) && events.contains(&HomeEvent::Elvis(ElvisOrder::Sleep)));
    assert!(home.view.devices.iter().all(|device| !device.is_on));
    assert!(home.order(&HomeOrder::Scene("Volcano".into())).is_err());
    drop(home);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_light_that_does_not_obey_is_told_and_shown_as_it_is() {
    let (mut home, told, dir) = home("fails", true);
    said(&mut home, "turn off the lights").unwrap();
    assert!(!home.view.devices[0].is_on);
    until(&mut home, |home, events| events.contains(&HomeEvent::Failed("no answer".into())) && home.view.devices[0].is_on);
    assert!(told.lock().unwrap().is_empty() && home.view.backends[0].status == "no answer");
    // Switched off, its lights are not among "the lights" any more.
    home.set_enabled(Backend::Hue, false);
    assert_eq!(said(&mut home, "turn off the lights"), Err(words::NO_LIGHTS.into()));
    assert_eq!(home.call("home_control", &[("action".into(), "off".into())]), Some((words::NO_LIGHTS.into(), true)));
    assert_eq!(home.call("walk", &[]), None);
    drop(home);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn of_many_orders_a_slow_home_does_only_the_last() {
    // Nobody takes the jobs yet.
    let (mut home, ends) = Home::with([Backend::Hue].into_iter());
    home.view.backends[0].enabled = true;
    home.view.devices = vec![bulb("1", "Desk Lamp", "", DeviceKind::Dimmer)];
    for step in 0..=1000 {
        home.order(&HomeOrder::Set { target: String::new(), action: Action::Set, level: Some(step as f32 / 1000.), color: None }).unwrap();
    }
    assert!(home.waiting.len() <= 2, "{}", home.waiting.len());
    let (told, dir) = (Told::default(), folder("last"));
    let bulbs = Bulbs { devices: home.view.devices.clone(), told: told.clone(), fails: false };
    let to = dir.clone();
    std::thread::spawn(move || ends.run(to, vec![Box::new(bulbs)], Arc::new(|| {})));
    let last = |told: &Told| told.lock().unwrap().last().and_then(|wants| wants[0].level);
    until(&mut home, |home, _| last(&told) == Some(1.) && home.waiting.is_empty());
    assert!(told.lock().unwrap().len() <= 4);
    drop(home);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_home_is_as_it_was_after_a_restart() {
    let (mut before, _, dir) = home("stored", false);
    said(&mut before, "make the desk lamp red").unwrap();
    before.set_enabled(Backend::Hue, false);
    let wanted = before.view.devices.clone();
    let stored = || store::load(&dir).unwrap();
    until(&mut before, |_, _| stored().enabled.contains(&(Backend::Hue, false)));
    assert_eq!(stored().devices, wanted);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join(store::HOME)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    drop(before);
    let backends: Vec<Box<dyn HomeBackend>> = vec![Box::new(Bulbs { devices: Vec::new(), told: Told::default(), fails: false })];
    let after = begin(backends, &dir);
    assert!(!after.view.is_enabled(Backend::Hue), "what the operator said counts, not that it is set up");
    for broken in ["{", "[]", r#"{"devices":[{"id":"x"},{"id":"hue:1","name":3}],"enabled":{"hue":1}}"#] {
        store::save(&dir, store::HOME, broken).unwrap();
        assert!(store::load(&dir).is_ok_and(|stored| stored == Stored::default()) || broken == "{");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

static RIG: Mutex<Vec<Option<(f32, [u8; 3])>>> = Mutex::new(Vec::new());

struct FakeRig;

impl Rig for FakeRig {
    fn light(&self, level: f32, color: [u8; 3]) {
        RIG.lock().unwrap().push(Some((level, color)));
    }
}

impl Drop for FakeRig {
    fn drop(&mut self) {
        RIG.lock().unwrap().push(None);
    }
}

#[test]
fn the_rig_is_taken_with_the_first_light_and_given_back_with_the_last() {
    let mut rig = ArtNetDmxBackend::opened_by(PathBuf::new(), |_| Ok(Box::new(FakeRig)));
    let want = |on, level| [Want { id: "artnet:washes".into(), on, level, color: None }];
    let mut out = Vec::new();
    assert!(!rig.load(Vec::new()), "only the operator switches it on");
    rig.enable(true);
    assert!(RIG.lock().unwrap().is_empty() && rig.status() == "Silent", "that alone sends nothing");
    rig.apply(&want(true, Some(0.5)), &mut out).unwrap();
    rig.apply(&want(true, Some(0.2)), &mut out).unwrap();
    assert_eq!(rig.status(), "Sending");
    rig.apply(&want(false, None), &mut out).unwrap();
    assert_eq!(std::mem::take(&mut *RIG.lock().unwrap()), [Some((0.5, [255; 3])), Some((0.2, [255; 3])), None]);
    rig.apply(&want(true, None), &mut out).unwrap();
    rig.enable(false);
    assert_eq!((RIG.lock().unwrap().last().cloned(), rig.devices()[0].is_on), (Some(None), false));
    // Another desk keeps it.
    let mut rig = ArtNetDmxBackend::opened_by(PathBuf::new(), |_| Err("show control already active at x".into()));
    let why = rig.apply(&want(true, None), &mut out).unwrap_err();
    assert!(why.contains("Another light desk") && !rig.devices()[0].is_on);
}
