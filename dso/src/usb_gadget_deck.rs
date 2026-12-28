//! What the USB pane is: the controls of each device, laid out over the whole surface, and what fingers on them send. No drawing and no USB here: contacts go
//! in, reports come out.
#![forbid(unsafe_code)]
use crate::host::Instant;
use makepad_os_dwc3_gadget::usb2::*;
use makepad_widgets::{dvec2, Rect, Vec2d};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Piano,
    Keyboard,
    Touchpad,
    Gamepad,
    Serial,
    Media,
    Composite,
    /// A sound card, whose playback the audio view shows.
    Audio,
    /// Not a device of its own: one from the front port, forwarded.
    Passthrough,
}
impl Mode {
    pub const ALL: [(Self, &'static str); 9] = [
        (Self::Piano, "piano"),
        (Self::Keyboard, "keyboard"),
        (Self::Touchpad, "touchpad"),
        (Self::Gamepad, "gamepad"),
        (Self::Serial, "serial"),
        (Self::Media, "media"),
        (Self::Composite, "composite"),
        (Self::Audio, "audio"),
        (Self::Passthrough, "passthrough"),
    ];
    /// The device this mode is; `None` where a front device takes its place.
    pub fn profile(self) -> Option<GadgetProfile> {
        Some(match self {
            Self::Piano => GadgetProfile::UsbMidi,
            Self::Keyboard => GadgetProfile::HidKeyboard,
            Self::Touchpad => GadgetProfile::HidMouse,
            Self::Gamepad => GadgetProfile::HidGamepad,
            Self::Serial => GadgetProfile::CdcSerial,
            Self::Media => GadgetProfile::HidMedia,
            Self::Composite => GadgetProfile::CompositeDebug,
            Self::Audio => GadgetProfile::UsbAudio,
            Self::Passthrough => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Room in a row.
    Gap,
    Key(u8),
    /// A bit of the report's modifier byte.
    Modifier(u8),
    /// A shortcut: modifiers, key and its label.
    Chord(u8, u8, &'static str),
    Lamp(u8, &'static str),
    Note(u8),
    Octave(i8),
    Velocity(i8),
    OctaveValue,
    VelocityValue,
    Sustain,
    LastNote,
    Bend,
    Modulation,
    Pointer,
    Scroll,
    Button(u8, &'static str),
    Speed,
    Stick(u8),
    Cross,
    PadButton(u8, &'static str),
    Consumer(u16, &'static str),
    Macro(u8),
}
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub rect: Rect,
    pub role: Role,
}

/// US layout: usage, plain and shifted character.
const CHARACTERS: [(u8, char, char); 48] = [
    (0x04, 'a', 'A'), (0x05, 'b', 'B'), (0x06, 'c', 'C'), (0x07, 'd', 'D'), (0x08, 'e', 'E'), (0x09, 'f', 'F'),
    (0x0a, 'g', 'G'), (0x0b, 'h', 'H'), (0x0c, 'i', 'I'), (0x0d, 'j', 'J'), (0x0e, 'k', 'K'), (0x0f, 'l', 'L'),
    (0x10, 'm', 'M'), (0x11, 'n', 'N'), (0x12, 'o', 'O'), (0x13, 'p', 'P'), (0x14, 'q', 'Q'), (0x15, 'r', 'R'),
    (0x16, 's', 'S'), (0x17, 't', 'T'), (0x18, 'u', 'U'), (0x19, 'v', 'V'), (0x1a, 'w', 'W'), (0x1b, 'x', 'X'),
    (0x1c, 'y', 'Y'), (0x1d, 'z', 'Z'), (0x1e, '1', '!'), (0x1f, '2', '@'), (0x20, '3', '#'), (0x21, '4', '$'),
    (0x22, '5', '%'), (0x23, '6', '^'), (0x24, '7', '&'), (0x25, '8', '*'), (0x26, '9', '('), (0x27, '0', ')'),
    (0x2c, ' ', ' '), (0x2d, '-', '_'), (0x2e, '=', '+'), (0x2f, '[', '{'), (0x30, ']', '}'), (0x31, '\\', '|'),
    (0x33, ';', ':'), (0x34, '\'', '"'), (0x35, '`', '~'), (0x36, ',', '<'), (0x37, '.', '>'), (0x38, '/', '?'),
];
pub fn character(usage: u8, shift: bool) -> Option<char> {
    CHARACTERS.iter().find(|c| c.0 == usage).map(|c| if shift { c.2 } else { c.1 })
}
pub mod key {
    pub const ENTER: u8 = 0x28;
    pub const ESCAPE: u8 = 0x29;
    pub const BACKSPACE: u8 = 0x2a;
    pub const TAB: u8 = 0x2b;
    pub const CAPS: u8 = 0x39;
    pub const F1: u8 = 0x3a;
    pub const F12: u8 = 0x45;
    pub const HOME: u8 = 0x4a;
    pub const PAGE_UP: u8 = 0x4b;
    pub const DELETE: u8 = 0x4c;
    pub const END: u8 = 0x4d;
    pub const PAGE_DOWN: u8 = 0x4e;
    pub const RIGHT: u8 = 0x4f;
    pub const LEFT: u8 = 0x50;
    pub const DOWN: u8 = 0x51;
    pub const UP: u8 = 0x52;
}
pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;
pub const CMD: u8 = 8;

pub fn key_name(usage: u8) -> &'static str {
    match usage {
        key::ENTER => "Enter",
        key::ESCAPE => "Esc",
        key::BACKSPACE => "Bksp",
        key::TAB => "Tab",
        0x2c => "Space",
        key::CAPS => "Caps",
        key::HOME => "Home",
        key::PAGE_UP => "PgUp",
        key::DELETE => "Del",
        key::END => "End",
        key::PAGE_DOWN => "PgDn",
        key::RIGHT => "→",
        key::LEFT => "←",
        key::DOWN => "↓",
        key::UP => "↑",
        _ => "",
    }
}

/// What a macro key can send. A long press on the key moves it to the next one.
const MACROS: [(&str, u8, u8); 18] = [
    ("F13", 0, 0x68), ("F14", 0, 0x69), ("F15", 0, 0x6a), ("F16", 0, 0x6b), ("F17", 0, 0x6c), ("F18", 0, 0x6d),
    ("Copy", CTRL, 0x06), ("Paste", CTRL, 0x19), ("Cut", CTRL, 0x1b), ("Undo", CTRL, 0x1d), ("Save", CTRL, 0x16),
    ("Find", CTRL, 0x09), ("Refresh", 0, 0x3e), ("Print Scr", 0, 0x46), ("Lock", CMD, 0x0f),
    ("Alt Tab", ALT, key::TAB), ("Terminal", CTRL | ALT, 0x17), ("Close", ALT, 0x3d),
];

// ---- layout ---------------------------------------------------------------------------------

const GAP: f64 = 5.;
fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { pos: dvec2(x, y), size: dvec2(w.max(0.), h.max(0.)) }
}
/// Split a row by weight.
fn row(out: &mut Vec<Cell>, area: Rect, items: &[(f64, Role)]) {
    let units: f64 = items.iter().map(|i| i.0).sum();
    let mut at = 0.;
    for &(weight, role) in items {
        let x = area.pos.x + (area.size.x + GAP) * at / units;
        at += weight;
        let w = (area.size.x + GAP) * weight / units - GAP;
        if role != Role::Gap {
            out.push(Cell { rect: rect(x, area.pos.y, w, area.size.y), role });
        }
    }
}
/// Split an area into rows by weight.
fn rows(area: Rect, weights: &[f64]) -> Vec<Rect> {
    let total: f64 = weights.iter().sum();
    let mut at = 0.;
    weights.iter().map(|weight| {
        let y = area.pos.y + (area.size.y + GAP) * at / total;
        at += weight;
        rect(area.pos.x, y, area.size.x, (area.size.y + GAP) * weight / total - GAP)
    }).collect()
}
fn letters(out: &mut Vec<Cell>, area: Rect, before: &[(f64, Role)], usages: &[u8], after: &[(f64, Role)]) {
    let keys = usages.iter().map(|&u| (1., Role::Key(u)));
    let items: Vec<_> = before.iter().copied().chain(keys).chain(after.iter().copied()).collect();
    row(out, area, &items);
}
/// The five rows of a US keyboard, 15 units wide.
fn typing_rows(out: &mut Vec<Cell>, r: &[Rect]) {
    use Role::{Key as K, Modifier as M};
    letters(out, r[0], &[], &[0x35, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e],
        &[(2., K(key::BACKSPACE))]);
    letters(out, r[1], &[(1.5, K(key::TAB))],
        &[0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13, 0x2f, 0x30], &[(1.5, K(0x31))]);
    letters(out, r[2], &[(1.75, K(key::CAPS))],
        &[0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f, 0x33, 0x34], &[(2.25, K(key::ENTER))]);
    letters(out, r[3], &[(2., M(SHIFT))], &[0x1d, 0x1b, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38],
        &[(1., K(key::DELETE)), (1., K(key::UP)), (1., K(key::END))]);
    row(out, r[4], &[(1.25, M(CTRL)), (1.25, M(CMD)), (1.25, M(ALT)), (7., K(0x2c)), (1.25, K(key::HOME)),
        (1., K(key::LEFT)), (1., K(key::DOWN)), (1., K(key::RIGHT))]);
}
fn piano(out: &mut Vec<Cell>, area: Rect, octave: u8, whites: usize) {
    let w = area.size.x / whites as f64;
    let base = 12 * (octave + 1);
    let note = |i: usize| base + 12 * (i / 7) as u8 + [0, 2, 4, 5, 7, 9, 11][i % 7];
    for i in 0..whites {
        out.push(Cell { rect: rect(area.pos.x + i as f64 * w + 1., area.pos.y, w - 2., area.size.y), role: Role::Note(note(i)) });
    }
    // Later cells lie on top, so the raised keys win where they cover the others.
    for i in (0..whites - 1).filter(|i| !matches!(i % 7, 2 | 6)) {
        let x = area.pos.x + (i as f64 + 1.) * w - w * 0.31;
        out.push(Cell { rect: rect(x, area.pos.y, w * 0.62, area.size.y * 0.6), role: Role::Note(note(i) + 1) });
    }
}
pub fn is_black(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}
/// The controls of a mode over a surface of this size. Later cells lie on top.
pub fn layout(mode: Mode, size: Vec2d, octave: u8) -> Vec<Cell> {
    use Role::*;
    let mut out = Vec::new();
    let area = rect(8., 6., size.x - 16., size.y - 14.);
    let (x, y, w, h) = (area.pos.x, area.pos.y, area.size.x, area.size.y);
    match mode {
        Mode::Audio | Mode::Passthrough => {}
        Mode::Keyboard => {
            let r = rows(area, &[0.8, 0.8, 1., 1., 1., 1., 1.]);
            row(&mut out, r[0], &[
                (1.5, Chord(CTRL, 0x06, "Copy")), (1.5, Chord(CTRL, 0x19, "Paste")), (1.5, Chord(CTRL, 0x1b, "Cut")),
                (1.5, Chord(CTRL, 0x1d, "Undo")), (1.5, Chord(CTRL, 0x16, "Save")), (1.5, Chord(CTRL, 0x09, "Find")),
                (1.5, Chord(ALT, key::TAB, "Alt Tab")), (1.5, Chord(CTRL | ALT, 0x17, "Terminal")),
                (1., Lamp(2, "CAPS")), (1., Lamp(1, "NUM")), (1., Lamp(4, "SCRL")),
            ]);
            let mut functions = vec![(1.5, Key(key::ESCAPE))];
            functions.extend((key::F1..=key::F12).map(|u| (1., Key(u))));
            functions.extend([(0.75, Key(key::PAGE_UP)), (0.75, Key(key::PAGE_DOWN))]);
            row(&mut out, r[1], &functions);
            typing_rows(&mut out, &r[2..]);
        }
        // The terminal's own keyboard: the control characters a shell needs, then the keys.
        Mode::Serial => {
            let r = rows(area, &[0.85, 1., 1., 1., 1., 1.]);
            row(&mut out, r[0], &[
                (1.5, Key(key::ESCAPE)), (1., Chord(CTRL, 0x06, "^C")), (1., Chord(CTRL, 0x07, "^D")),
                (1., Chord(CTRL, 0x1d, "^Z")), (1., Chord(CTRL, 0x0f, "^L")), (1., Chord(CTRL, 0x04, "^A")),
                (1., Chord(CTRL, 0x08, "^E")), (1., Chord(CTRL, 0x15, "^R")), (1., Key(key::F1)), (1., Key(key::F1 + 1)),
                (1., Key(key::F1 + 9)), (1.25, Key(key::PAGE_UP)), (1.25, Key(key::PAGE_DOWN)),
            ]);
            typing_rows(&mut out, &r[1..]);
        }
        Mode::Piano => {
            row(&mut out, rect(x, y, w, 46.), &[
                (1., Octave(-1)), (1.1, OctaveValue), (1., Octave(1)), (0.3, Gap),
                (1., Velocity(-8)), (1.1, VelocityValue), (1., Velocity(8)), (0.3, Gap), (1.4, Sustain), (0.3, Gap), (3.6, LastNote),
            ]);
            let (top, tall) = (y + 54., h - 54.);
            out.push(Cell { rect: rect(x, top, 58., tall), role: Bend });
            out.push(Cell { rect: rect(x + 64., top, 58., tall), role: Modulation });
            piano(&mut out, rect(x + 130., top, w - 130., tall), octave, if w > 800. { 15 } else { 10 });
        }
        Mode::Touchpad => {
            let buttons = 74.;
            out.push(Cell { rect: rect(x, y, w - 58., h - buttons - GAP), role: Pointer });
            out.push(Cell { rect: rect(x + w - 53., y, 53., h - buttons - GAP), role: Scroll });
            row(&mut out, rect(x, y + h - buttons, w, buttons),
                &[(3., Button(1, "Left")), (1.6, Button(4, "Middle")), (3., Button(2, "Right"))]);
            out.push(Cell { rect: rect(x + w - 58. - 98., y + 10., 88., 34.), role: Speed });
        }
        Mode::Gamepad => {
            let shoulder = 54.;
            for (at, a, b) in [(x, PadButton(6, "L1"), PadButton(8, "L2")), (x + w * 0.68, PadButton(9, "R2"), PadButton(7, "R1"))] {
                row(&mut out, rect(at, y, w * 0.32, shoulder), &[(1., a), (1., b)]);
            }
            let (top, tall) = (y + shoulder + 10., h - shoulder - 10.);
            let side = (w * 0.27).min(tall * 0.6);
            let mid = |cx: f64, cy: f64, s: f64| rect(cx - s * 0.5, cy - s * 0.5, s, s);
            let (left, right) = (x + side * 0.5, x + w - side * 0.5);
            let upper = top + side * 0.5;
            out.push(Cell { rect: mid(left, upper, side), role: Cross });
            // Each face button keeps its place in the diamond: A below, B right, X left, Y above.
            let (arm, button) = (side * 0.33, side * 0.34);
            for (dx, dy, bit, name) in [(0., 1., 0, "A"), (1., 0., 1, "B"), (-1., 0., 3, "X"), (0., -1., 4, "Y")] {
                out.push(Cell { rect: mid(right + dx * arm, upper + dy * arm, button), role: PadButton(bit, name) });
            }
            let stick = (tall * 0.5).min(w * 0.23);
            let low = y + h - stick * 0.5;
            out.push(Cell { rect: mid(x + w * 0.355, low, stick), role: Stick(0) });
            out.push(Cell { rect: mid(x + w * 0.645, low, stick), role: Stick(1) });
            // Between the D-pad and the diamond, however narrow the pane.
            let between = (w - 2. * side - 16.).min(250.);
            row(&mut out, rect(x + (w - between) * 0.5, top + 14., between, 44.),
                &[(1., PadButton(10, "Select")), (0.8, PadButton(12, "Home")), (1., PadButton(11, "Start"))]);
        }
        Mode::Media => {
            let r = rows(area, &[1.7, 1.2, 1.]);
            row(&mut out, r[0], &[
                (1., Consumer(consumer::PREVIOUS, "Previous")), (1.5, Consumer(consumer::PLAY_PAUSE, "Play / Pause")),
                (1., Consumer(consumer::NEXT, "Next")), (1., Consumer(consumer::STOP, "Stop")),
            ]);
            row(&mut out, r[1], &[
                (1., Consumer(consumer::VOLUME_DOWN, "Volume −")), (1., Consumer(consumer::MUTE, "Mute")),
                (1., Consumer(consumer::VOLUME_UP, "Volume +")), (0.2, Gap),
                (1., Consumer(consumer::BRIGHTNESS_DOWN, "Bright −")), (1., Consumer(consumer::BRIGHTNESS_UP, "Bright +")),
            ]);
            row(&mut out, r[2], &std::array::from_fn::<_, 6, _>(|i| (1., Macro(i as u8))));
        }
        Mode::Composite => {
            let r = rows(area, &[1., 1.15]);
            piano(&mut out, r[0], octave, if w > 800. { 15 } else { 10 });
            let (top, tall) = (r[1].pos.y + 4., r[1].size.y - 4.);
            let pad = w * 0.52;
            out.push(Cell { rect: rect(x, top, pad - 48., tall - 57.), role: Pointer });
            out.push(Cell { rect: rect(x + pad - 43., top, 43., tall - 57.), role: Scroll });
            row(&mut out, rect(x, top + tall - 52., pad, 52.), &[(1., Button(1, "Left")), (1., Button(2, "Right"))]);
            let keys = rows(rect(x + pad + 10., top, w - pad - 10., tall), &[1.; 4]);
            row(&mut out, keys[0], &[(1., Key(key::ESCAPE)), (1., Key(key::TAB)), (1., Key(key::BACKSPACE)), (1., Key(key::ENTER))]);
            row(&mut out, keys[1], &[(1., Chord(CTRL, 0x06, "Copy")), (1., Chord(CTRL, 0x19, "Paste")), (1., Chord(CTRL, 0x1d, "Undo")), (1., Chord(ALT, key::TAB, "Alt Tab"))]);
            row(&mut out, keys[2], &[(1., Octave(-1)), (1., Octave(1)), (1., Key(key::UP)), (1., Lamp(2, "CAPS"))]);
            row(&mut out, keys[3], &[(1., Key(0x2c)), (1., Key(key::LEFT)), (1., Key(key::DOWN)), (1., Key(key::RIGHT))]);
        }
    }
    out
}

// ---- contacts -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Keyboard(BootKeyboardReport),
    Mouse(MouseReport),
    Midi(MidiEventPacket),
    Gamepad(GamepadReport),
    Media(MediaReport),
    /// A key for the terminal instead of the bus.
    Type { usage: u8, modifiers: u8 },
}
#[derive(Clone, Copy)]
struct Contact {
    role: Role,
    rect: Rect,
    from: Vec2d,
    at: Vec2d,
    since: Instant,
}
/// One touch of the pad, from its first finger down to its last finger up.
#[derive(Default)]
struct Gesture {
    since: Option<Instant>,
    fingers: usize,
    travelled: bool,
    /// The touch began right after a tap, so moving it drags.
    follows_tap: bool,
    dragging: bool,
    last_tap: Option<Instant>,
    /// Fractions of a step not sent yet: pointer, then wheel.
    motion: Vec2d,
    wheel: Vec2d,
}
const TAP: Duration = Duration::from_millis(220);
const TAP_SLOP: f64 = 7.;
const LONG_PRESS: Duration = Duration::from_millis(600);
const REPEAT_AFTER: Duration = Duration::from_millis(420);
const REPEAT_EVERY: Duration = Duration::from_millis(33);
const SPEEDS: [f64; 4] = [0.6, 1., 1.6, 2.4];
/// Finger travel for one wheel step.
const NOTCH: f64 = 18.;

pub struct Deck {
    pub mode: Mode,
    pub cells: Vec<Cell>,
    size: Vec2d,
    contacts: BTreeMap<u64, Contact>,
    /// Modifiers for the next key, and those that stay until tapped again.
    latched: u8,
    locked: u8,
    /// A held modifier was used in a chord, so letting go does not latch it.
    chorded: bool,
    /// The terminal keyboard's own caps lock.
    caps: bool,
    pub leds: KeyboardLeds,
    repeat: Option<(Instant, u8, u8)>,
    octave: u8,
    velocity: u8,
    sustain: bool,
    bend: u16,
    modulation: u8,
    /// Notes the host is playing.
    pub host_notes: u128,
    pub last_note: String,
    gesture: Gesture,
    speed: usize,
    pub macros: [u8; 6],
    /// Bumped by every visible change.
    pub revision: u64,
}
impl Default for Deck {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            cells: Vec::new(),
            size: Vec2d::default(),
            contacts: BTreeMap::new(),
            latched: 0,
            locked: 0,
            chorded: false,
            caps: false,
            leds: Default::default(),
            repeat: None,
            octave: 3,
            velocity: 100,
            sustain: false,
            bend: 8192,
            modulation: 0,
            host_notes: 0,
            last_note: String::new(),
            gesture: Gesture::default(),
            speed: 1,
            macros: [0, 1, 2, 3, 4, 5],
            revision: 0,
        }
    }
}
impl Deck {
    fn relayout(&mut self) {
        self.cells = layout(self.mode, self.size, self.octave);
        self.revision += 1;
    }
    pub fn resize(&mut self, size: Vec2d) {
        if self.size != size {
            self.size = size;
            self.relayout();
        }
    }
    /// Take the shape of another device. The caller has released the old one.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.relayout();
    }
    fn typing(&self) -> bool {
        self.mode == Mode::Serial
    }
    fn held(&self) -> impl Iterator<Item = Role> + '_ {
        self.contacts.values().map(|c| c.role)
    }
    pub fn modifiers(&self) -> u8 {
        self.held().fold(self.latched | self.locked, |m, role| match role {
            Role::Modifier(bit) => m | bit,
            Role::Chord(bits, ..) => m | bits,
            _ => m,
        })
    }
    /// The control at a point of the deck.
    pub fn cell_at(&self, at: Vec2d) -> Option<&Cell> { self.cells.iter().rev().find(|c| c.rect.contains(at)) }
    pub fn touch(&mut self, id: u64, phase: Phase, at: Vec2d, now: Instant, out: &mut Vec<Output>) {
        match phase {
            Phase::Down => {
                let Some(cell) = self.cell_at(at).copied() else { return };
                self.contacts.insert(id, Contact { role: cell.role, rect: cell.rect, from: at, at, since: now });
                self.down(id, cell.role, now, out);
            }
            Phase::Move => {
                let Some(contact) = self.contacts.get_mut(&id) else { return };
                let step = at - contact.at;
                contact.at = at;
                let contact = *contact;
                self.drag(id, contact, step, out);
            }
            Phase::Up => {
                let Some(contact) = self.contacts.remove(&id) else { return };
                self.up(contact, now, out);
            }
        }
        self.revision += 1;
    }
    /// Let go of everything, so nothing stays pressed on the host.
    pub fn release(&mut self, out: &mut Vec<Output>) {
        // A forwarded device has no controls here.
        let Some(profile) = self.mode.profile() else { return };
        if profile.keyboard() {
            out.push(Output::Keyboard(Default::default()));
        }
        if profile.mouse() {
            out.push(Output::Mouse(Default::default()));
        }
        if profile.midi() {
            for note in self.held().filter_map(|r| if let Role::Note(n) = r { Some(n) } else { None }).collect::<Vec<_>>() {
                out.push(Output::Midi(MidiEventPacket::note_off(0, note, 0)));
            }
            out.push(Output::Midi(MidiEventPacket::control_change(0, 64, 0)));
            out.push(Output::Midi(MidiEventPacket::control_change(0, 123, 0)));
            if self.bend != 8192 {
                out.push(Output::Midi(MidiEventPacket::pitch_bend(0, 8192)));
            }
        }
        match self.mode {
            Mode::Gamepad => out.push(Output::Gamepad(Default::default())),
            Mode::Media => out.push(Output::Media(MediaReport::Consumer(0))),
            _ => {}
        }
        self.contacts.clear();
        (self.latched, self.locked, self.chorded, self.repeat) = (0, 0, false, None);
        (self.sustain, self.bend, self.host_notes) = (false, 8192, 0);
        self.gesture = Gesture::default();
        self.last_note.clear();
        self.revision += 1;
    }
    /// Key repeat for the terminal. On the bus the host repeats keys itself.
    pub fn tick(&mut self, now: Instant, out: &mut Vec<Output>) {
        if let Some((due, usage, modifiers)) = self.repeat {
            if now >= due {
                self.repeat = Some((now + REPEAT_EVERY, usage, modifiers));
                out.push(Output::Type { usage, modifiers });
            }
        }
    }
    fn keyboard(&self) -> Output {
        let mut keys = [0; 6];
        let mut n = 0;
        for role in self.held() {
            if let Role::Key(usage) | Role::Chord(_, usage, _) = role {
                if n == 6 {
                    // ErrorRollOver: more keys are down than the report holds.
                    keys = [1; 6];
                    break;
                }
                if !keys.contains(&usage) {
                    keys[n] = usage;
                    n += 1;
                }
            }
        }
        Output::Keyboard(BootKeyboardReport { modifiers: self.modifiers(), keys })
    }
    fn mouse(&self) -> MouseReport {
        let buttons = self.held().fold(u8::from(self.gesture.dragging), |b, role| match role {
            Role::Button(bit, _) => b | bit,
            _ => b,
        });
        MouseReport { buttons, ..Default::default() }
    }
    fn gamepad(&self) -> Output {
        let mut report = GamepadReport::default();
        for contact in self.contacts.values() {
            match contact.role {
                Role::PadButton(bit, _) => report.buttons |= 1 << bit,
                Role::Cross => report.hat = direction(contact),
                Role::Stick(side) => {
                    let v = deflection(contact);
                    let axes = [(v.x * 127.).round() as i8, (v.y * 127.).round() as i8];
                    if side == 0 { report.left = axes } else { report.right = axes }
                }
                _ => {}
            }
        }
        Output::Gamepad(report)
    }
    fn sounding(&self, note: u8) -> bool {
        self.held().any(|r| r == Role::Note(note))
    }
    fn play(&mut self, note: u8, on: bool, out: &mut Vec<Output>) {
        let packet = if on { MidiEventPacket::note_on(0, note, self.velocity) } else { MidiEventPacket::note_off(0, note, 0) };
        self.last_note = makepad_os_dwc3_gadget::telemetry::describe_midi(packet);
        out.push(Output::Midi(packet));
    }
    fn down(&mut self, id: u64, role: Role, now: Instant, out: &mut Vec<Output>) {
        match role {
            Role::Key(usage) | Role::Chord(_, usage, _) => {
                self.chorded = true;
                if self.typing() {
                    if usage == key::CAPS {
                        self.caps = !self.caps;
                        return;
                    }
                    let modifiers = self.modifiers() ^ if self.caps && (4..0x1e).contains(&usage) { SHIFT } else { 0 };
                    out.push(Output::Type { usage, modifiers });
                    self.repeat = Some((now + REPEAT_AFTER, usage, modifiers));
                } else {
                    out.push(self.keyboard())
                }
            }
            Role::Modifier(_) => {
                self.chorded = false;
                if !self.typing() {
                    out.push(self.keyboard())
                }
            }
            Role::Note(note) => {
                if self.contacts.iter().all(|(&other, c)| other == id || c.role != role) {
                    self.play(note, true, out)
                }
            }
            Role::Octave(step) => {
                self.octave = self.octave.saturating_add_signed(step).min(7);
                self.relayout();
            }
            Role::Velocity(step) => self.velocity = self.velocity.saturating_add_signed(step).clamp(1, 127),
            Role::Sustain => {
                self.sustain = !self.sustain;
                out.push(Output::Midi(MidiEventPacket::control_change(0, 64, if self.sustain { 127 } else { 0 })));
            }
            Role::Bend | Role::Modulation => {
                if let Some(&contact) = self.contacts.get(&id) {
                    self.strip(contact, out)
                }
            }
            Role::Pointer => {
                let fingers = self.held().filter(|&r| r == Role::Pointer).count();
                let g = &mut self.gesture;
                if fingers == 1 {
                    let follows_tap = g.last_tap.take().is_some_and(|t| now.duration_since(t) < TAP);
                    *g = Gesture { since: Some(now), follows_tap, ..Default::default() };
                }
                g.fingers = g.fingers.max(fingers);
            }
            Role::Button(..) => out.push(Output::Mouse(self.mouse())),
            Role::Speed => self.speed = (self.speed + 1) % SPEEDS.len(),
            Role::Stick(_) | Role::Cross | Role::PadButton(..) => out.push(self.gamepad()),
            Role::Consumer(usage, _) => out.push(Output::Media(MediaReport::Consumer(usage))),
            _ => {}
        }
    }
    fn drag(&mut self, id: u64, contact: Contact, step: Vec2d, out: &mut Vec<Output>) {
        match contact.role {
            // A finger sliding over the keys plays each one it reaches.
            Role::Note(old) => {
                let next = self.cells.iter().rev().find(|c| c.rect.contains(contact.at)).map(|c| c.role);
                let Some(Role::Note(note)) = next else { return };
                if note == old {
                    return;
                }
                let sounding = self.sounding(note);
                if let Some(c) = self.contacts.get_mut(&id) {
                    c.role = Role::Note(note)
                }
                if !self.sounding(old) {
                    self.play(old, false, out)
                }
                if !sounding {
                    self.play(note, true, out)
                }
            }
            Role::Bend | Role::Modulation => self.strip(contact, out),
            Role::Pointer => self.point(contact, step, out),
            Role::Scroll => self.scroll(step, out),
            Role::Stick(_) | Role::Cross => out.push(self.gamepad()),
            _ => {}
        }
    }
    fn up(&mut self, contact: Contact, now: Instant, out: &mut Vec<Output>) {
        match contact.role {
            Role::Key(_) | Role::Chord(..) => {
                self.repeat = None;
                self.latched = 0;
                if !self.typing() {
                    out.push(self.keyboard())
                }
            }
            Role::Modifier(bit) => {
                if !self.chorded {
                    // Tap: for the next key. Again: until the third tap.
                    if self.locked & bit != 0 {
                        self.locked &= !bit
                    } else if self.latched & bit != 0 {
                        self.latched &= !bit;
                        self.locked |= bit
                    } else {
                        self.latched |= bit
                    }
                }
                if !self.typing() {
                    out.push(self.keyboard())
                }
            }
            Role::Note(note) => {
                if !self.sounding(note) {
                    self.play(note, false, out)
                }
            }
            Role::Bend => {
                self.bend = 8192;
                out.push(Output::Midi(MidiEventPacket::pitch_bend(0, 8192)));
            }
            Role::Pointer if !self.held().any(|r| r == Role::Pointer) => self.lift(now, out),
            Role::Button(..) => out.push(Output::Mouse(self.mouse())),
            Role::Stick(_) | Role::Cross | Role::PadButton(..) => out.push(self.gamepad()),
            Role::Consumer(..) => out.push(Output::Media(MediaReport::Consumer(0))),
            Role::Macro(i) => {
                let slot = &mut self.macros[usize::from(i)];
                if now.duration_since(contact.since) >= LONG_PRESS {
                    *slot = (*slot + 1) % MACROS.len() as u8;
                } else if contact.rect.contains(contact.at) {
                    let (_, modifiers, usage) = MACROS[usize::from(*slot) % MACROS.len()];
                    let press = BootKeyboardReport { modifiers, keys: [usage, 0, 0, 0, 0, 0] };
                    out.push(Output::Media(MediaReport::Macro(press)));
                    out.push(Output::Media(MediaReport::Macro(Default::default())));
                }
            }
            _ => {}
        }
    }
    fn strip(&mut self, contact: Contact, out: &mut Vec<Output>) {
        let level = 1. - ((contact.at.y - contact.rect.pos.y) / contact.rect.size.y).clamp(0., 1.);
        if contact.role == Role::Bend {
            let bend = (level * 16383.).round() as u16;
            if bend != self.bend {
                self.bend = bend;
                out.push(Output::Midi(MidiEventPacket::pitch_bend(0, bend)));
            }
        } else {
            let value = (level * 127.).round() as u8;
            if value != self.modulation {
                self.modulation = value;
                out.push(Output::Midi(MidiEventPacket::control_change(0, 1, value)));
            }
        }
    }
    fn point(&mut self, contact: Contact, step: Vec2d, out: &mut Vec<Output>) {
        if !self.gesture.travelled {
            if contact.at.distance(&contact.from) < TAP_SLOP {
                return;
            }
            self.gesture.travelled = true;
            if self.gesture.follows_tap && self.gesture.fingers == 1 {
                self.gesture.dragging = true;
                out.push(Output::Mouse(self.mouse()));
            }
        }
        let fingers = self.held().filter(|&r| r == Role::Pointer).count();
        if self.gesture.fingers > 1 {
            // Two fingers move together: each carries its share of the scroll.
            return self.scroll(step * (1. / fingers.max(1) as f64), out);
        }
        // Slow fingers aim, quick ones cross the screen.
        let gain = SPEEDS[self.speed] * (1. + ((step.length() - 4.) / 20.).clamp(0., 1.5));
        let whole = take_whole(&mut self.gesture.motion, step * gain);
        let (mut x, mut y) = (whole.x as i32, whole.y as i32);
        while x != 0 || y != 0 {
            let (dx, dy) = (x.clamp(-127, 127), y.clamp(-127, 127));
            out.push(Output::Mouse(MouseReport { dx: dx as i8, dy: dy as i8, ..self.mouse() }));
            (x, y) = (x - dx, y - dy);
        }
    }
    /// The content follows the fingers: down shows what is above, right what is to the left.
    fn scroll(&mut self, step: Vec2d, out: &mut Vec<Output>) {
        let whole = take_whole(&mut self.gesture.wheel, step * (1. / NOTCH));
        if whole != Vec2d::default() {
            let (wheel, pan) = (whole.y.clamp(-127., 127.) as i8, -whole.x.clamp(-127., 127.) as i8);
            out.push(Output::Mouse(MouseReport { wheel, pan, ..self.mouse() }));
        }
    }
    /// The last finger left the pad.
    fn lift(&mut self, now: Instant, out: &mut Vec<Output>) {
        let g = std::mem::take(&mut self.gesture);
        if g.dragging {
            out.push(Output::Mouse(self.mouse()));
        } else if !g.travelled && g.since.is_some_and(|t| now.duration_since(t) < TAP) {
            let button = match g.fingers { 1 => 1, 2 => 2, _ => 4 };
            let held = self.mouse();
            out.push(Output::Mouse(MouseReport { buttons: held.buttons | button, ..held }));
            out.push(Output::Mouse(held));
            self.gesture.last_tap = (g.fingers == 1).then_some(now);
        }
    }

    // ---- what the widget shows ----

    /// 0 at rest, 1 pressed or on, in between for a modifier that waits for its key.
    pub fn active(&self, role: Role) -> f32 {
        let on = match role {
            Role::Modifier(bit) if self.locked & bit != 0 => true,
            Role::Modifier(bit) if self.latched & bit != 0 => return 0.6,
            Role::Sustain => self.sustain,
            Role::Note(note) if self.host_notes >> note & 1 != 0 && !self.sounding(note) => return 0.6,
            Role::Key(key::CAPS) if self.typing() => self.caps,
            Role::Lamp(bit, _) => self.leds.0 & bit != 0,
            _ => false,
        };
        f32::from(on || self.held().any(|r| r == role))
    }
    /// The position a strip, stick, D-pad or pad shows, from its top left corner, 0 to 1.
    /// A D-pad gives its direction; none is negative.
    pub fn value(&self, role: Role) -> Vec2d {
        let contact = self.contacts.values().find(|c| c.role == role);
        match role {
            Role::Bend => dvec2(0.5, f64::from(self.bend) / 16383.),
            Role::Modulation => dvec2(0., f64::from(self.modulation) / 127.),
            Role::Stick(_) => contact.map_or(Vec2d::default(), deflection) * 0.5 + dvec2(0.5, 0.5),
            Role::Cross => {
                let hat = contact.map_or(GamepadReport::HAT_RELEASED, direction);
                dvec2(if hat == GamepadReport::HAT_RELEASED { -1. } else { f64::from(hat) }, 0.)
            }
            _ => contact.map_or(dvec2(-1., -1.), |c| (c.at - c.rect.pos) / c.rect.size),
        }
    }
    pub fn label(&self, role: Role) -> std::borrow::Cow<'static, str> {
        let shift = self.modifiers() & SHIFT != 0;
        match role {
            Role::Key(usage) => match character(usage, shift) {
                Some(' ') | None if (key::F1..=key::F12).contains(&usage) => format!("F{}", usage - key::F1 + 1).into(),
                Some(' ') | None => key_name(usage).into(),
                Some(c) => c.to_ascii_uppercase().to_string().into(),
            },
            Role::Modifier(bit) => match bit { CTRL => "Ctrl", SHIFT => "Shift", ALT => "Alt", _ => "Cmd" }.into(),
            Role::Chord(_, _, name) | Role::Lamp(_, name) | Role::Button(_, name) | Role::PadButton(_, name)
            | Role::Consumer(_, name) => name.into(),
            Role::Note(note) if note % 12 == 0 => makepad_os_dwc3_gadget::telemetry::note_name(note).into(),
            Role::Octave(step) => if step < 0 { "Oct −" } else { "Oct +" }.into(),
            Role::Velocity(step) => if step < 0 { "Vel −" } else { "Vel +" }.into(),
            Role::OctaveValue => self.octave.to_string().into(),
            Role::VelocityValue => self.velocity.to_string().into(),
            Role::Sustain => "Sustain".into(),
            Role::LastNote => if self.last_note.is_empty() { "Play, or send MIDI from the host".into() } else { self.last_note.clone().into() },
            Role::Bend => "Bend".into(),
            Role::Modulation => "Mod".into(),
            Role::Speed => format!("Speed {}", SPEEDS[self.speed]).into(),
            Role::Macro(i) => MACROS[usize::from(self.macros[usize::from(i)]) % MACROS.len()].0.into(),
            _ => "".into(),
        }
    }
    /// A second, smaller line under the label.
    pub fn hint(&self, role: Role) -> &'static str {
        match role {
            Role::Macro(_) => "hold to change",
            Role::Scroll => "Scroll",
            Role::Pointer if self.contacts.is_empty() && self.mode == Mode::Touchpad => {
                "Tap to click   ·   tap and drag   ·   two fingers scroll or right-click"
            }
            _ => "",
        }
    }
    /// The macro bindings as saved.
    pub fn saved_macros(&self) -> String {
        self.macros.map(|i| MACROS[usize::from(i) % MACROS.len()].0).join(",")
    }
    pub fn load_macros(&mut self, saved: &str) {
        for (slot, name) in self.macros.iter_mut().zip(saved.trim().split(',')) {
            if let Some(i) = MACROS.iter().position(|m| m.0 == name) {
                *slot = i as u8
            }
        }
        self.revision += 1;
    }
    pub fn host_midi(&mut self, packet: MidiEventPacket) {
        let [cin, _, note, velocity] = packet.0;
        let bit = 1u128 << (note & 127);
        match cin & 15 {
            9 if velocity != 0 => self.host_notes |= bit,
            8 | 9 => self.host_notes &= !bit,
            11 if matches!(note, 120 | 123) => self.host_notes = 0,
            _ => {}
        }
        self.last_note = format!("Host   {}", makepad_os_dwc3_gadget::telemetry::describe_midi(packet));
        self.revision += 1;
    }
}
fn take_whole(rest: &mut Vec2d, step: Vec2d) -> Vec2d {
    let sum = *rest + step;
    let whole = dvec2(sum.x.trunc(), sum.y.trunc());
    *rest = sum - whole;
    whole
}
/// A stick's tilt, at most 1 long. It springs from the middle of its ring, not from the touch.
fn deflection(c: &Contact) -> Vec2d {
    let v = (c.at - c.rect.pos - c.rect.size * 0.5) / (c.rect.size.x * 0.34);
    let length = v.length();
    if length > 1. { v * (1. / length) } else { v }
}
fn direction(c: &Contact) -> u8 {
    let v = c.at - c.rect.pos - c.rect.size * 0.5;
    if v.length() < c.rect.size.x * 0.1 {
        return GamepadReport::HAT_RELEASED;
    }
    // Eight sectors, clockwise from up.
    let turn = v.x.atan2(-v.y) / std::f64::consts::TAU;
    ((turn * 8.).round() as i32).rem_euclid(8) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Hand {
        deck: Deck,
        now: Instant,
    }
    impl Hand {
        fn new(mode: Mode) -> Self {
            let mut deck = Deck::default();
            deck.resize(dvec2(1024., 556.));
            deck.set_mode(mode);
            Self { deck, now: Instant::now() }
        }
        fn center(&self, role: Role) -> Vec2d {
            let r = self.deck.cells.iter().find(|c| c.role == role).unwrap_or_else(|| panic!("{role:?}")).rect;
            // Low on the control, where no black key covers a white one.
            r.pos + dvec2(r.size.x * 0.5, r.size.y * 0.9)
        }
        fn touch(&mut self, id: u64, phase: Phase, at: Vec2d) -> Vec<Output> {
            let mut out = Vec::new();
            self.deck.touch(id, phase, at, self.now, &mut out);
            out
        }
        fn tap(&mut self, role: Role) -> Vec<Output> {
            let at = self.center(role);
            let mut out = self.touch(1, Phase::Down, at);
            out.extend(self.touch(1, Phase::Up, at));
            out
        }
        fn wait(&mut self, ms: u64) {
            self.now += Duration::from_millis(ms)
        }
    }
    fn keys(modifiers: u8, usage: u8) -> Output {
        Output::Keyboard(BootKeyboardReport { modifiers, keys: [usage, 0, 0, 0, 0, 0] })
    }

    #[test]
    fn every_control_fits_the_panel_and_can_be_reached() {
        for mode in [Mode::Audio, Mode::Passthrough] {
            assert!(layout(mode, dvec2(1024., 556.), 3).is_empty());
        }
        for (mode, name) in Mode::ALL.into_iter().filter(|m| !matches!(m.0, Mode::Audio | Mode::Passthrough)) {
            // Full width, beside the bus drawer, and the terminal's half-height keyboard.
            for size in [dvec2(1024., 556.), dvec2(684., 556.), dvec2(1024., 262.)] {
                if size.y < 300. && mode != Mode::Serial {
                    continue;
                }
                let cells = layout(mode, size, 3);
                assert!(!cells.is_empty());
                for (i, cell) in cells.iter().enumerate() {
                    let r = cell.rect;
                    assert!(r.pos.x >= 0. && r.pos.y >= 0. && r.pos.x + r.size.x <= size.x + 0.01 && r.pos.y + r.size.y <= size.y + 0.01,
                        "{name} {:?} {r:?}", cell.role);
                    assert!(r.size.x >= 26. && r.size.y >= 30., "{name} {:?} is too small to touch: {r:?}", cell.role);
                    let low = r.pos + dvec2(r.size.x * 0.5, r.size.y * 0.9);
                    let top = cells.iter().rposition(|c| c.rect.contains(low));
                    assert_eq!(top, Some(i), "{name} {:?} is covered", cell.role);
                }
            }
        }
    }
    #[test]
    fn modifiers_hold_latch_and_lock() {
        let mut h = Hand::new(Mode::Keyboard);
        assert_eq!(h.tap(Role::Key(4)), [keys(0, 4), keys(0, 0)]);
        h.tap(Role::Modifier(SHIFT));
        assert_eq!(h.deck.label(Role::Key(0x1e)), "!");
        assert_eq!(h.tap(Role::Key(4)), [keys(SHIFT, 4), keys(0, 0)], "one key only");
        h.tap(Role::Modifier(CTRL));
        h.tap(Role::Modifier(CTRL));
        for _ in 0..2 {
            assert_eq!(h.tap(Role::Key(6)), [keys(CTRL, 6), keys(CTRL, 0)], "locked");
        }
        h.tap(Role::Modifier(CTRL));
        assert_eq!(h.deck.modifiers(), 0);
        let alt = h.center(Role::Modifier(ALT));
        assert_eq!(h.touch(9, Phase::Down, alt), [keys(ALT, 0)]);
        assert_eq!(h.tap(Role::Key(key::TAB)), [keys(ALT, key::TAB), keys(ALT, 0)]);
        assert_eq!(h.touch(9, Phase::Up, alt), [keys(0, 0)], "a chord does not latch");
        for (id, usage) in (4..11).enumerate() {
            let at = h.center(Role::Key(usage));
            let out = h.touch(20 + id as u64, Phase::Down, at);
            if id == 6 {
                assert_eq!(out, [Output::Keyboard(BootKeyboardReport { modifiers: 0, keys: [1; 6] })]);
            }
        }
    }
    #[test]
    fn the_terminal_keyboard_types_with_caps_control_and_repeat() {
        let mut h = Hand::new(Mode::Serial);
        let typed = |usage, modifiers| Output::Type { usage, modifiers };
        assert_eq!(h.tap(Role::Chord(CTRL, 6, "^C")), [typed(6, CTRL)]);
        assert!(h.tap(Role::Key(key::CAPS)).is_empty());
        assert_eq!(h.tap(Role::Key(4)), [typed(4, SHIFT)]);
        assert_eq!(h.tap(Role::Key(0x1e)), [typed(0x1e, 0)], "caps lock leaves digits alone");
        let at = h.center(Role::Key(key::LEFT));
        h.touch(1, Phase::Down, at);
        let mut out = Vec::new();
        for _ in 0..60 {
            h.wait(10);
            h.deck.tick(h.now, &mut out);
        }
        assert!((4..=7).contains(&out.len()), "{}", out.len());
        h.touch(1, Phase::Up, at);
        out.clear();
        h.wait(1000);
        h.deck.tick(h.now, &mut out);
        assert!(out.is_empty());
    }
    #[test]
    fn piano_glides_shares_notes_between_fingers_and_springs_back() {
        let mut h = Hand::new(Mode::Piano);
        let on = |n| Output::Midi(MidiEventPacket::note_on(0, n, 100));
        let off = |n| Output::Midi(MidiEventPacket::note_off(0, n, 0));
        let (c, d) = (h.center(Role::Note(48)), h.center(Role::Note(50)));
        assert_eq!(h.touch(1, Phase::Down, c), [on(48)]);
        assert_eq!(h.touch(1, Phase::Move, d), [off(48), on(50)]);
        assert_eq!(h.touch(2, Phase::Down, d), []);
        assert_eq!(h.touch(1, Phase::Up, d), []);
        assert_eq!(h.touch(2, Phase::Up, d), [off(50)]);
        let sharp = h.deck.cells.iter().find(|c| c.role == Role::Note(49)).unwrap().rect;
        assert_eq!(h.touch(1, Phase::Down, sharp.pos + sharp.size * 0.5), [on(49)], "the raised key is on top");
        h.touch(1, Phase::Up, d);
        let bend = h.center(Role::Bend);
        assert!(matches!(h.touch(1, Phase::Down, bend)[..], [Output::Midi(p)] if p.0[0] == 14 && p.0[3] < 64));
        assert_eq!(h.touch(1, Phase::Up, bend), [Output::Midi(MidiEventPacket::pitch_bend(0, 8192))]);
        h.tap(Role::Octave(1));
        assert!(h.deck.cells.iter().any(|c| c.role == Role::Note(84)));
        h.deck.host_midi(MidiEventPacket::note_on(0, 62, 9));
        assert_eq!(h.deck.active(Role::Note(62)), 0.6);
        h.deck.host_midi(MidiEventPacket::note_on(0, 62, 0));
        assert_eq!(h.deck.active(Role::Note(62)), 0.);
    }
    #[test]
    fn touchpad_moves_clicks_drags_and_scrolls() {
        let mut h = Hand::new(Mode::Touchpad);
        let at = dvec2(400., 250.);
        let buttons = |b| Output::Mouse(MouseReport { buttons: b, ..Default::default() });
        let sum = |out: &[Output], f: fn(&MouseReport) -> i8| out.iter().map(|o| match o {
            Output::Mouse(m) => i32::from(f(m)),
            _ => panic!(),
        }).sum::<i32>();
        // A tap clicks, and moving right after it drags.
        h.touch(1, Phase::Down, at);
        assert_eq!(h.touch(1, Phase::Up, at), [buttons(1), buttons(0)]);
        h.wait(80);
        h.touch(1, Phase::Down, at);
        let out = h.touch(1, Phase::Move, at + dvec2(20., 0.));
        assert_eq!(out[0], buttons(1));
        assert!(matches!(out[1], Output::Mouse(m) if m.buttons == 1 && m.dx > 0));
        assert_eq!(h.touch(1, Phase::Up, at), [buttons(0)]);
        // Slow motion loses no fraction, and a quick jump is split into reports.
        h.wait(1000);
        h.deck.speed = 0;
        h.touch(1, Phase::Down, at);
        h.touch(1, Phase::Move, at + dvec2(8., 0.));
        let out: Vec<_> = (1..=100).flat_map(|i| h.touch(1, Phase::Move, at + dvec2(8. + i as f64, 0.))).collect();
        assert!((59..=61).contains(&sum(&out, |m| m.dx)));
        let out = h.touch(1, Phase::Move, at + dvec2(-300., 0.));
        assert!(out.len() > 1 && sum(&out, |m| m.dx.max(-127)) < -200);
        assert_eq!(h.touch(1, Phase::Up, at), [], "a move is no click");
        // Two fingers scroll without moving the pointer, or right-click.
        h.wait(1000);
        let b = at + dvec2(80., 0.);
        h.touch(1, Phase::Down, at);
        h.touch(2, Phase::Down, b);
        let mut out = Vec::new();
        for i in 1..=10 {
            let d = dvec2(0., f64::from(i) * 9.);
            out.extend(h.touch(1, Phase::Move, at + d));
            out.extend(h.touch(2, Phase::Move, b + d));
        }
        assert!((4..=5).contains(&sum(&out, |m| m.wheel)));
        assert_eq!((sum(&out, |m| m.dx), sum(&out, |m| m.dy)), (0, 0));
        h.touch(1, Phase::Up, at);
        assert_eq!(h.touch(2, Phase::Up, b), []);
        h.wait(1000);
        h.touch(1, Phase::Down, at);
        h.touch(2, Phase::Down, b);
        h.touch(1, Phase::Up, at);
        assert_eq!(h.touch(2, Phase::Up, b), [buttons(2), buttons(0)]);
        // A held button and a moving finger drag together.
        let left = h.center(Role::Button(1, "Left"));
        assert_eq!(h.touch(5, Phase::Down, left), [buttons(1)]);
        h.touch(1, Phase::Down, at);
        assert!(matches!(h.touch(1, Phase::Move, at + dvec2(0., 30.))[..], [Output::Mouse(m), ..] if m.buttons == 1 && m.dy > 0));
    }
    #[test]
    fn gamepad_media_and_release() {
        let mut h = Hand::new(Mode::Gamepad);
        let pad = |out: Vec<Output>| match out[..] { [Output::Gamepad(r)] => r, _ => panic!("{out:?}") };
        let cross = h.deck.cells.iter().find(|c| c.role == Role::Cross).unwrap().rect;
        let mid = cross.pos + cross.size * 0.5;
        for (hat, v) in [(0, (0., -1.)), (1, (1., -1.)), (2, (1., 0.)), (4, (0., 1.)), (6, (-1., 0.)), (7, (-1., -1.))] {
            let at = mid + dvec2(v.0, v.1) * (cross.size.x * 0.3);
            assert_eq!(pad(h.touch(1, Phase::Down, at)).hat, hat);
            assert_eq!(pad(h.touch(1, Phase::Up, at)), GamepadReport::default());
        }
        let stick = h.deck.cells.iter().find(|c| c.role == Role::Stick(1)).unwrap().rect;
        let mid = stick.pos + stick.size * 0.5;
        h.touch(1, Phase::Down, mid);
        assert_eq!(pad(h.touch(1, Phase::Move, mid + dvec2(900., 0.))).right, [127, 0]);
        let a = h.center(Role::PadButton(0, "A"));
        let both = pad(h.touch(2, Phase::Down, a));
        assert_eq!((both.buttons, both.right), (1, [127, 0]));
        let mut out = Vec::new();
        h.deck.release(&mut out);
        assert_eq!(pad(out), GamepadReport::default());

        let mut h = Hand::new(Mode::Media);
        let play = Role::Consumer(consumer::PLAY_PAUSE, "Play / Pause");
        assert_eq!(h.tap(play), [0xcd, 0].map(|u| Output::Media(MediaReport::Consumer(u))));
        assert_eq!(h.tap(Role::Macro(0)).len(), 2);
        let at = h.center(Role::Macro(0));
        h.touch(1, Phase::Down, at);
        h.wait(700);
        assert_eq!(h.touch(1, Phase::Up, at), [], "a long press changes the key");
        let saved = h.deck.saved_macros();
        assert_eq!(saved, "F14,F14,F15,F16,F17,F18");
        let mut other = Deck::default();
        other.load_macros("Copy,nonsense,F14");
        assert_eq!(other.saved_macros(), "Copy,F14,F14,F16,F17,F18");
    }
}
