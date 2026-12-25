//! The three drawn parts of the USB pane: the deck of controls, the serial terminal and
//! the bus log. Each reads its state from the panel and draws it in one batch.
#![forbid(unsafe_code)]
use crate::{
    app_actions::is_tap,
    usb_gadget_deck::{is_black, Phase, Role},
    usb_gadget_panel::Panel,
    Instrument,
};
use makepad_os_dwc3_gadget::{telemetry::Direction, usb2::consumer};
use makepad_terminal_core::{StyleFlags, TermKeyCode};
use makepad_widgets::{event::TouchState, *};

/// How a control is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Script, ScriptHook)]
#[repr(u32)]
pub enum UsbFace {
    #[pick]
    Key = 0,
    WhiteKey = 1,
    BlackKey = 2,
    Strip = 3,
    Pad = 4,
    Stick = 5,
    Cross = 6,
    Lamp = 7,
    Play = 8,
    Next = 9,
    Previous = 10,
    Stop = 11,
    Round = 12,
}

script_mod! {
    use mod.prelude.widgets_internal.*
    let glass_lens = mod.dso.instrument_styles.glass_lens
    let UsbFace = set_type_default() do #(UsbFace::script_api(vm))

    set_type_default() do #(DrawUsbFace::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let size = self.rect_size
            let p = self.pos * size
            let sdf = Sdf2d.viewport_px(p, self.draw_pass.dpi_factor)
            let mid = size * 0.5
            let signal = self.accent.rgb
            match self.face {
                UsbFace.Key => {
                    return glass_lens(self.pos, size, 10.0, self.active, 0.0, self.active * 0.5, 0.0, self.glass, self.accent)
                }
                UsbFace.Round => {
                    return glass_lens(self.pos, size, size.y * 0.5, self.active, 0.0, self.active * 0.5, 0.0, self.glass, self.accent)
                }
                UsbFace.WhiteKey => {
                    sdf.box(0.5, -8.0, size.x - 1.0, size.y + 7.0, 7.0)
                    let ivory = mix(vec3(0.93, 0.95, 0.94), vec3(0.80, 0.84, 0.83), self.pos.y * self.pos.y)
                    let lit = mix(signal, vec3(1.0), 0.30)
                    let body = mix(ivory, lit, self.active * (0.55 + 0.45 * self.pos.y))
                    let lip = smoothstep(size.y - 9.0, size.y - 6.0, p.y) * (1.0 - self.active)
                    sdf.fill(vec4(mix(body, vec3(0.62, 0.67, 0.67), lip), 1.0))
                    return sdf.result
                }
                UsbFace.BlackKey => {
                    sdf.box(0.5, -8.0, size.x - 1.0, size.y + 7.5, 6.0)
                    sdf.fill(vec4(0.02, 0.03, 0.035, 1.0))
                    sdf.box(4.0, -8.0, size.x - 8.0, size.y - 2.0, 4.0)
                    let top = mix(vec3(0.17, 0.20, 0.21), vec3(0.09, 0.11, 0.12), self.pos.y)
                    sdf.fill(vec4(mix(top, signal * 0.85, self.active), 1.0))
                    return sdf.result
                }
                UsbFace.Strip => {
                    sdf.box(0.5, 0.5, size.x - 1.0, size.y - 1.0, 10.0)
                    sdf.fill(vec4(self.glass.rgb * 0.55, 1.0))
                    // `value.x` is where the fill starts: the bend strip fills from its middle.
                    let track = size.y - 20.0
                    let level = 10.0 + track * (1.0 - self.value.y)
                    let rest = 10.0 + track * (1.0 - self.value.x)
                    sdf.box(8.0, min(level, rest), size.x - 16.0, max(abs(level - rest), 1.0), 3.0)
                    sdf.fill(vec4(signal * 0.62, 1.0))
                    sdf.box(5.0, level - 3.0, size.x - 10.0, 6.0, 3.0)
                    sdf.fill(vec4(mix(signal, vec3(1.0), 0.55), 1.0))
                    return sdf.result
                }
                UsbFace.Pad => {
                    sdf.box(0.5, 0.5, size.x - 1.0, size.y - 1.0, 12.0)
                    let cell = abs(fract(p / 32.0) - vec2(0.5)) * 32.0
                    let dots = 1.0 - smoothstep(0.7, 1.6, length(vec2(16.0) - cell))
                    let spot = length(p - self.value * size)
                    let glow = step(0.0, self.value.x) * (1.0 - smoothstep(0.0, 74.0, spot)) * 0.45
                    let ring = step(0.0, self.value.x) * (1.0 - smoothstep(1.0, 2.6, abs(spot - 25.0)))
                    let body = self.glass.rgb * 0.46 + vec3(dots * 0.11) + signal * glow + signal * ring * 0.7
                    sdf.fill_keep(vec4(body, 1.0))
                    sdf.stroke(vec4(self.glass.rgb * 1.3, 1.0), 1.0)
                    return sdf.result
                }
                UsbFace.Stick => {
                    let r = mid.x - 1.0
                    sdf.circle(mid.x, mid.y, r)
                    sdf.fill_keep(vec4(self.glass.rgb * 0.42, 1.0))
                    sdf.stroke(vec4(self.glass.rgb * 1.35, 1.0), 1.5)
                    // The knob's centre travels 0.34 of the ring's width each way.
                    let knob = mid + (self.value - vec2(0.5)) * size.x * 0.68
                    sdf.circle(knob.x, knob.y + 3.0, r * 0.47)
                    sdf.fill(vec4(0.0, 0.0, 0.0, 0.35))
                    sdf.circle(knob.x, knob.y, r * 0.46)
                    let cap = mix(self.glass.rgb * 1.25, signal * 0.75, self.active)
                    sdf.fill_keep(vec4(cap, 1.0))
                    sdf.stroke(vec4(mix(cap, vec3(1.0), 0.4), 1.0), 1.5)
                    return sdf.result
                }
                UsbFace.Cross => {
                    let arm = size.x * 0.17
                    let reach = size.x * 0.49
                    sdf.box(mid.x - arm, mid.y - reach, arm * 2.0, reach * 2.0, 9.0)
                    sdf.box(mid.x - reach, mid.y - arm, reach * 2.0, arm * 2.0, 9.0)
                    let base = self.glass.rgb * 0.95
                    // Light the part of the cross the direction points at.
                    let turn = self.value.x * 0.785398
                    let toward = dot(p - mid, vec2(sin(turn), -cos(turn))) / reach
                    let lit = step(0.0, self.value.x) * smoothstep(0.12, 0.42, toward)
                    sdf.fill_keep(vec4(mix(base, signal * 0.8, lit), 1.0))
                    sdf.stroke(vec4(self.glass.rgb * 1.6, 1.0), 1.0)
                    sdf.circle(mid.x, mid.y, arm * 0.45)
                    sdf.fill(vec4(self.glass.rgb * 0.6, 1.0))
                    return sdf.result
                }
                UsbFace.Lamp => {
                    sdf.box(0.5, 0.5, size.x - 1.0, size.y - 1.0, 10.0)
                    sdf.fill(vec4(self.glass.rgb * 0.45, 1.0))
                    sdf.box(mid.x - 11.0, size.y - 10.0, 22.0, 4.0, 2.0)
                    sdf.fill(vec4(mix(self.glass.rgb * 1.2, mix(signal, vec3(1.0), 0.35), self.active), 1.0))
                    return sdf.result
                }
                UsbFace.Play => {
                    sdf.move_to(mid.x - 23.0, mid.y - 15.0)
                    sdf.line_to(mid.x + 3.0, mid.y)
                    sdf.line_to(mid.x - 23.0, mid.y + 15.0)
                    sdf.close_path()
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    sdf.box(mid.x + 9.0, mid.y - 15.0, 6.0, 30.0, 1.5)
                    sdf.box(mid.x + 20.0, mid.y - 15.0, 6.0, 30.0, 1.5)
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    return sdf.result
                }
                UsbFace.Next => {
                    sdf.move_to(mid.x - 14.0, mid.y - 14.0)
                    sdf.line_to(mid.x + 8.0, mid.y)
                    sdf.line_to(mid.x - 14.0, mid.y + 14.0)
                    sdf.close_path()
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    sdf.box(mid.x + 9.0, mid.y - 14.0, 5.0, 28.0, 1.5)
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    return sdf.result
                }
                UsbFace.Previous => {
                    // Clockwise, as the fill needs.
                    sdf.move_to(mid.x + 14.0, mid.y + 14.0)
                    sdf.line_to(mid.x - 8.0, mid.y)
                    sdf.line_to(mid.x + 14.0, mid.y - 14.0)
                    sdf.close_path()
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    sdf.box(mid.x - 14.0, mid.y - 14.0, 5.0, 28.0, 1.5)
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    return sdf.result
                }
                UsbFace.Stop => {
                    sdf.box(mid.x - 12.0, mid.y - 12.0, 24.0, 24.0, 2.0)
                    sdf.fill(vec4(self.ink.rgb, 1.0))
                    return sdf.result
                }
                _ => { return vec4(0.0) }
            }
        }
    }
    mod.widgets.UsbDeck = set_type_default() do #(UsbDeck::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_regular{font_size: 12}}
    }
    mod.widgets.UsbTerminal = set_type_default() do #(UsbTerminal::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 11}}
    }
    mod.widgets.UsbLog = set_type_default() do #(UsbLog::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 9}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawUsbFace {
    #[deref] draw_super: DrawQuad,
    #[live] face: UsbFace,
    #[live] glass: Vec4f,
    #[live] accent: Vec4f,
    #[live] ink: Vec4f,
    #[live] value: Vec2f,
    #[live] active: f32,
}

const INK: Vec4f = vec4(0.92, 0.95, 0.93, 1.);
const DIM: Vec4f = vec4(0.62, 0.70, 0.69, 1.);
const DARK: Vec4f = vec4(0.13, 0.18, 0.18, 1.);

/// Draw one line of text centred on a point, smaller where it is wider than its room.
fn centered(cx: &mut Cx2d, draw: &mut DrawText, at: Vec2d, room: f64, size: f32, ink: Vec4f, text: &str) {
    draw.text_style.font_size = size;
    draw.color = ink;
    let mut laid = draw.layout(cx, 0., 0., None, false, Align::default(), text).size_in_lpxs;
    if f64::from(laid.width) > room {
        draw.text_style.font_size = size * room as f32 / laid.width;
        laid = draw.layout(cx, 0., 0., None, false, Align::default(), text).size_in_lpxs;
    }
    let pos = at - dvec2(f64::from(laid.width), f64::from(laid.height)) * 0.5;
    draw.draw_abs(cx, dvec2(pos.x.round(), pos.y.round()), text);
}

/// A tap that no control of the pane took counts for the scope screen.
fn pane_tap(cx: &mut Cx, up: &FingerUpEvent) {
    let state = cx.get_global::<Instrument>();
    if state.focus && is_tap(up) { state.plot_tap(up.time, up.abs); }
}

#[derive(Script, ScriptHook, Widget)]
pub struct UsbDeck {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_face: DrawUsbFace,
    #[live] draw_text: DrawText,
}
impl UsbDeck {
    fn contact(&mut self, cx: &mut Cx, id: u64, phase: Phase, at: Vec2d) {
        let origin = self.area.rect(cx).pos;
        let Some(panel) = Panel::from_cx(cx) else { return };
        panel.touch(id, phase, at - origin);
        self.area.redraw(cx);
    }
}
impl Widget for UsbDeck {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        if let Event::TouchUpdate(update) = event {
            // Every finger counts, whichever control it is on.
            let rect = self.area.rect(cx);
            for touch in &update.touches {
                match touch.state {
                    TouchState::Start if rect.contains(touch.abs) => self.contact(cx, touch.uid, Phase::Down, touch.abs),
                    TouchState::Move => self.contact(cx, touch.uid, Phase::Move, touch.abs),
                    TouchState::Stop | TouchState::Cancel => self.contact(cx, touch.uid, Phase::Up, touch.abs),
                    _ => {}
                }
            }
            return;
        }
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.contact(cx, u64::MAX, Phase::Down, e.abs),
            Hit::FingerMove(e) => self.contact(cx, u64::MAX, Phase::Move, e.abs),
            Hit::FingerUp(e) => {
                self.contact(cx, u64::MAX, Phase::Up, e.abs);
                let at = e.abs - self.area.rect(cx).pos;
                if Panel::from_cx(cx).is_some_and(|p| p.deck.cell_at(at).is_none()) { pane_tap(cx, &e); }
            }
            _ => {}
        }
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        let area = cx.walk_turtle_with_area(&mut self.area, walk);
        let mut labels = Vec::new();
        {
            let Some(state) = cx.has_global::<Instrument>().then(|| cx.get_global::<Instrument>()) else { return DrawStep::done() };
            (self.draw_face.glass, self.draw_face.accent) = state.theme.control_colors();
            let deck = &mut state.usb_gadget.deck;
            deck.resize(area.size);
            for cell in &deck.cells {
                let label = deck.label(cell.role).into_owned();
                labels.push((*cell, label, deck.hint(cell.role), deck.active(cell.role), deck.value(cell.role)));
            }
        }
        for (cell, _, _, active, value) in &labels {
            let rect = Rect { pos: area.pos + cell.rect.pos, size: cell.rect.size };
            let face = match cell.role {
                Role::Note(note) => if is_black(note) { UsbFace::BlackKey } else { UsbFace::WhiteKey },
                Role::Bend | Role::Modulation => UsbFace::Strip,
                Role::Pointer | Role::Scroll => UsbFace::Pad,
                Role::Stick(_) => UsbFace::Stick,
                Role::Cross => UsbFace::Cross,
                Role::Lamp(..) => UsbFace::Lamp,
                Role::PadButton(bit, _) if bit < 5 => UsbFace::Round,
                Role::OctaveValue | Role::VelocityValue | Role::LastNote => continue,
                _ => UsbFace::Key,
            };
            let mut paint = |cx: &mut Cx2d, face, rect| {
                self.draw_face.face = face;
                self.draw_face.ink = INK;
                self.draw_face.active = *active;
                self.draw_face.value = vec2f(value.x as f32, value.y as f32);
                self.draw_face.draw_abs(cx, rect);
            };
            paint(cx, face, rect);
            if let Role::Consumer(usage, _) = cell.role {
                let icon = match usage {
                    consumer::PLAY_PAUSE => UsbFace::Play,
                    consumer::NEXT => UsbFace::Next,
                    consumer::PREVIOUS => UsbFace::Previous,
                    consumer::STOP => UsbFace::Stop,
                    _ => continue,
                };
                paint(cx, icon, Rect { pos: rect.pos, size: dvec2(rect.size.x, rect.size.y - 34.) });
            }
        }
        for (cell, label, hint, active, _) in &labels {
            let (size, mid) = (cell.rect.size, area.pos + cell.rect.pos + cell.rect.size * 0.5);
            let foot = area.pos.y + cell.rect.pos.y + size.y;
            let (at, font, ink) = match cell.role {
                Role::Note(_) => (dvec2(mid.x, foot - 24.), 11., DARK),
                Role::Bend | Role::Modulation => (dvec2(mid.x, foot - 20.), 9., INK),
                Role::Lamp(..) => (mid - dvec2(0., 4.), 9., if *active > 0. { INK } else { DIM }),
                Role::Consumer(usage, _) if matches!(usage, consumer::PLAY_PAUSE | consumer::NEXT | consumer::PREVIOUS | consumer::STOP) =>
                    (dvec2(mid.x, foot - 26.), 12., DIM),
                Role::Consumer(..) => (mid, 14., INK),
                Role::Macro(_) => (mid - dvec2(0., 9.), 14., INK),
                Role::PadButton(bit, _) if bit < 5 => (mid, 20., INK),
                Role::Key(_) if label.chars().count() == 1 => (mid, 15., INK),
                Role::Key(_) | Role::Modifier(_) | Role::Chord(..) | Role::Speed => (mid, 11., INK),
                Role::OctaveValue | Role::VelocityValue => (mid, 14., INK),
                Role::LastNote => (mid, 11., DIM),
                _ => (mid, 13., INK),
            };
            if !label.is_empty() {
                centered(cx, &mut self.draw_text, at, size.x - 3., font, ink, label);
            }
            if !hint.is_empty() {
                let at = if matches!(cell.role, Role::Macro(_)) { mid + dvec2(0., 14.) } else { mid };
                centered(cx, &mut self.draw_text, at, size.x - 8., 9.5, DIM, hint);
            }
        }
        DrawStep::done()
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct UsbTerminal {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_bg: DrawColor,
    #[live] draw_text: DrawText,
    /// Rows above the live screen.
    #[rust] scrolled: f64,
    #[rust] drag_from: Option<(f64, f64)>,
    #[rust] cell: Vec2d,
}
impl UsbTerminal {
    fn fill(&mut self, cx: &mut Cx2d, x: f64, y: f64, w: f64, h: f64, color: Vec4f) {
        self.draw_bg.color = color;
        self.draw_bg.draw_abs(cx, Rect { pos: dvec2(x, y), size: dvec2(w, h) });
    }
    fn run(&mut self, cx: &mut Cx2d, x: f64, y: f64, color: Vec4f, text: &str) {
        self.draw_text.color = color;
        self.draw_text.draw_abs(cx, dvec2(x, y), text);
    }
    fn draw_hex(&mut self, cx: &mut Cx2d, origin: Vec2d, rows: usize) {
        let lines: Vec<(bool, String)> = {
            let hex = &cx.get_global::<Instrument>().usb_gadget.console.hex;
            self.scrolled = self.scrolled.clamp(0., hex.len().saturating_sub(rows) as f64);
            let end = hex.len() - self.scrolled as usize;
            hex.range(end.saturating_sub(rows)..end).map(|row| {
                let mut line: String = row.bytes.iter().map(|b| format!("{b:02X} ")).collect();
                line.push_str(&" ".repeat(3 * (16 - row.bytes.len()) + 2));
                line.extend(row.bytes.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { char::from(b) } else { '.' }));
                (row.sent, line)
            }).collect()
        };
        for (i, (sent, line)) in lines.iter().enumerate() {
            let y = origin.y + i as f64 * self.cell.y;
            let (name, ink) = if *sent { ("TX", vec4(0.55, 0.86, 0.68, 1.)) } else { ("RX", vec4(0.56, 0.78, 0.98, 1.)) };
            self.run(cx, origin.x, y, ink, name);
            self.run(cx, origin.x + 4. * self.cell.x, y, INK, line);
        }
    }
}
impl Widget for UsbTerminal {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        let hit = event.hits(cx, self.area);
        let Some(panel) = Panel::from_cx(cx) else { return };
        if !panel.reachable {
            return;
        }
        let console = &mut panel.console;
        match hit {
            Hit::KeyDown(e) if !e.modifiers.logo => {
                let m = e.modifiers;
                let code = match e.key_code {
                    KeyCode::ReturnKey | KeyCode::NumpadEnter => TermKeyCode::Return,
                    KeyCode::Tab => TermKeyCode::Tab,
                    KeyCode::Backspace => TermKeyCode::Backspace,
                    KeyCode::Escape => TermKeyCode::Escape,
                    KeyCode::Delete => TermKeyCode::Delete,
                    KeyCode::Insert => TermKeyCode::Insert,
                    KeyCode::ArrowUp => TermKeyCode::Up,
                    KeyCode::ArrowDown => TermKeyCode::Down,
                    KeyCode::ArrowLeft => TermKeyCode::Left,
                    KeyCode::ArrowRight => TermKeyCode::Right,
                    KeyCode::Home => TermKeyCode::Home,
                    KeyCode::End => TermKeyCode::End,
                    KeyCode::PageUp => TermKeyCode::PageUp,
                    KeyCode::PageDown => TermKeyCode::PageDown,
                    KeyCode::F1 => TermKeyCode::F1,
                    KeyCode::F2 => TermKeyCode::F2,
                    KeyCode::F3 => TermKeyCode::F3,
                    KeyCode::F4 => TermKeyCode::F4,
                    KeyCode::F5 => TermKeyCode::F5,
                    KeyCode::F6 => TermKeyCode::F6,
                    KeyCode::F7 => TermKeyCode::F7,
                    KeyCode::F8 => TermKeyCode::F8,
                    KeyCode::F9 => TermKeyCode::F9,
                    KeyCode::F10 => TermKeyCode::F10,
                    KeyCode::F11 => TermKeyCode::F11,
                    KeyCode::F12 => TermKeyCode::F12,
                    _ => TermKeyCode::None,
                };
                if code != TermKeyCode::None {
                    console.key(code, m.shift, m.control, m.alt);
                } else if m.control {
                    // No text event follows a control chord. Plain and Alt text arrive as text.
                    if let Some(c) = e.key_code.to_char(m.shift) {
                        console.character(c, true, m.alt);
                    }
                } else {
                    return;
                }
                self.scrolled = 0.;
            }
            Hit::TextInput(e) => {
                if e.was_paste {
                    console.paste(&e.input);
                } else {
                    for c in e.input.chars().filter(|c| !c.is_control()) {
                        console.character(c, false, false);
                    }
                }
                self.scrolled = 0.;
            }
            Hit::FingerDown(e) if e.is_primary_hit() => {
                cx.set_key_focus(self.area);
                self.drag_from = Some((e.abs.y, self.scrolled));
            }
            Hit::FingerMove(e) => {
                let Some((y, scrolled)) = self.drag_from else { return };
                self.scrolled = (scrolled + (e.abs.y - y) / self.cell.y.max(1.)).max(0.);
            }
            Hit::FingerUp(e) => pane_tap(cx, &e),
            Hit::FingerScroll(e) => self.scrolled = (self.scrolled - e.scroll.y / self.cell.y.max(1.)).max(0.),
            Hit::KeyFocus(_) | Hit::KeyFocusLost(_) => {}
            _ => return,
        }
        self.area.redraw(cx);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        let area = cx.walk_turtle_with_area(&mut self.area, walk);
        if !cx.has_global::<Instrument>() {
            return DrawStep::done();
        }
        // The advance of a long run, so its fraction of a pixel does not add up over a line.
        let run = self.draw_text.layout(cx, 0., 0., None, false, Align::default(), &"0".repeat(64)).size_in_lpxs;
        self.cell = dvec2(f64::from(run.width) / 64., f64::from(run.height).ceil());
        if self.cell.x <= 0. || self.cell.y <= 0. {
            return DrawStep::done();
        }
        let origin = area.pos + dvec2(10., 6.);
        let cols = (((area.size.x - 20.) / self.cell.x) as usize).max(20);
        let rows = (((area.size.y - 12.) / self.cell.y) as usize).max(1);
        let focused = cx.has_key_focus(self.area);
        let panel = &mut cx.get_global::<Instrument>().usb_gadget;
        let reachable = panel.reachable;
        let console = &mut panel.console;
        if (console.terminal.cols(), console.terminal.rows()) != (cols, rows) {
            console.terminal.resize(cols, rows);
        }
        let take_focus = reachable && std::mem::take(&mut console.take_focus);
        let hex = console.hex_view;
        let color = |c: [u8; 3]| vec4(f32::from(c[0]) / 255., f32::from(c[1]) / 255., f32::from(c[2]) / 255., 1.);
        self.fill(cx, area.pos.x, area.pos.y, area.size.x, area.size.y, vec4(0.027, 0.043, 0.051, 1.));
        if take_focus {
            cx.set_key_focus(self.area);
        }
        if hex {
            self.draw_hex(cx, origin, rows);
            return DrawStep::done();
        }
        // One run per stretch of cells that look the same.
        struct Run {
            col: usize,
            row: usize,
            cells: usize,
            fg: Vec4f,
            bg: Option<Vec4f>,
            underline: bool,
            text: String,
        }
        let mut runs: Vec<Run> = Vec::new();
        let mut caret = None;
        {
            let term = &cx.get_global::<Instrument>().usb_gadget.console.terminal;
            let screen = term.screen();
            let history = screen.scrollback_len();
            self.scrolled = self.scrolled.min(history as f64);
            let top = history - self.scrolled as usize;
            let (fg, bg) = (term.default_fg, term.default_bg);
            for row in 0..rows {
                let Some(cells) = screen.row_slice_virtual(top + row) else { break };
                let mut last = None;
                for (col, cell) in cells.iter().enumerate().take(cols) {
                    let style = cell.style;
                    if cell.flags.has(makepad_terminal_core::CellFlags::WIDE_TAIL) {
                        if let Some(run) = runs.last_mut().filter(|r| r.row == row) {
                            run.cells += 1
                        }
                        // The glyph after a wide one starts a run, so its column stays exact.
                        last = None;
                        continue;
                    }
                    if last != Some(style) {
                        last = Some(style);
                        let mut ink = style.fg.resolve(&term.palette.colors, fg);
                        let mut paper = style.bg.resolve(&term.palette.colors, bg);
                        let inverse = style.flags.has(StyleFlags::INVERSE);
                        if inverse {
                            std::mem::swap(&mut ink, &mut paper);
                        }
                        let dim = if style.flags.has(StyleFlags::FAINT) { 0.6 } else { 1. };
                        let mut ink = color([ink.r, ink.g, ink.b]);
                        ink = vec4(ink.x * dim, ink.y * dim, ink.z * dim, 1.);
                        let filled = inverse || style.bg != makepad_terminal_core::Color::Default;
                        runs.push(Run {
                            col,
                            row,
                            cells: 0,
                            fg: ink,
                            bg: filled.then(|| color([paper.r, paper.g, paper.b])),
                            underline: style.flags.underline() != 0,
                            text: String::new(),
                        });
                    }
                    if let Some(run) = runs.last_mut() {
                        run.cells += 1;
                        run.text.push(if style.flags.has(StyleFlags::INVISIBLE) { ' ' } else { cell.codepoint });
                    }
                }
            }
            if self.scrolled as usize == 0 && term.modes.cursor_visible {
                let (x, y) = (screen.cursor.x.min(cols - 1), screen.cursor.y);
                let under = screen.grid.row_slice(y).get(x).map_or(' ', |c| c.codepoint);
                caret = Some((x, y, under));
            }
        }
        let at = |col: usize, row: usize, cell: Vec2d| origin + dvec2(col as f64 * cell.x, row as f64 * cell.y);
        for run in &runs {
            let pos = at(run.col, run.row, self.cell);
            let width = run.cells as f64 * self.cell.x;
            if let Some(bg) = run.bg {
                self.fill(cx, pos.x, pos.y, width, self.cell.y, bg);
            }
            if run.underline {
                self.fill(cx, pos.x, pos.y + self.cell.y - 1.5, width, 1., run.fg);
            }
        }
        let (_, accent) = cx.get_global::<Instrument>().theme.control_colors();
        let accent = vec4(accent.x, accent.y, accent.z, 1.);
        if let Some((x, y, _)) = caret {
            let pos = at(x, y, self.cell);
            if focused || take_focus {
                self.fill(cx, pos.x, pos.y, self.cell.x, self.cell.y, accent);
            } else {
                self.fill(cx, pos.x, pos.y + self.cell.y - 2., self.cell.x, 2., accent);
            }
        }
        for run in &runs {
            let text = run.text.trim_end();
            if !text.is_empty() {
                let pos = at(run.col, run.row, self.cell);
                self.run(cx, pos.x, pos.y, run.fg, text);
            }
        }
        if let Some((x, y, under)) = caret.filter(|c| c.2 != ' ' && (focused || take_focus)) {
            let pos = at(x, y, self.cell);
            self.run(cx, pos.x, pos.y, DARK, under.encode_utf8(&mut [0; 4]));
        }
        DrawStep::done()
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct UsbLog {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_bg: DrawColor,
    #[live] draw_text: DrawText,
    /// Distance from the newest entry, which is on top.
    #[rust] offset: f64,
    #[rust] drag_from: Option<(f64, f64)>,
}
impl UsbLog {
    const ROW: f64 = 33.;
}
impl Widget for UsbLog {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.drag_from = Some((e.abs.y, self.offset)),
            Hit::FingerMove(e) => {
                let Some((y, offset)) = self.drag_from else { return };
                self.offset = offset + y - e.abs.y;
            }
            Hit::FingerUp(e) => pane_tap(cx, &e),
            Hit::FingerScroll(e) => self.offset += e.scroll.y,
            _ => return,
        }
        self.area.redraw(cx);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Default::default() });
        let area = cx.turtle().rect();
        self.draw_bg.color = vec4(0.027, 0.043, 0.051, 1.);
        self.draw_bg.draw_abs(cx, area);
        let mut rows = Vec::new();
        if cx.has_global::<Instrument>() {
            let log = &cx.get_global::<Instrument>().usb_gadget.log;
            self.offset = self.offset.clamp(0., (log.len() as f64 * Self::ROW - area.size.y).max(0.));
            let first = (self.offset / Self::ROW) as usize;
            for (i, line) in log.iter().rev().enumerate().skip(first).take((area.size.y / Self::ROW) as usize + 2) {
                let ink = match line.event.dir {
                    _ if line.event.note.error() => vec4(1.0, 0.48, 0.42, 1.),
                    Direction::Setup => vec4(0.97, 0.78, 0.46, 1.),
                    Direction::In => vec4(0.55, 0.86, 0.68, 1.),
                    Direction::Out => vec4(0.56, 0.78, 0.98, 1.),
                    Direction::Bus => vec4(0.78, 0.72, 0.95, 1.),
                };
                let detail = if line.bytes.is_empty() { format!("{:.3} s", f64::from(line.event.ms) / 1000.) } else { line.bytes.clone() };
                let column = if line.event.dir == Direction::Setup { 46. } else { 94. };
                rows.push((column, area.pos.y + i as f64 * Self::ROW - self.offset, ink, line.title.clone(), line.text.clone(), detail));
            }
        }
        for (column, y, ink, title, text, detail) in rows {
            let x = area.pos.x + 8.;
            self.draw_text.color = ink;
            self.draw_text.draw_abs(cx, dvec2(x, y + 4.), &title);
            self.draw_text.color = INK;
            self.draw_text.draw_abs(cx, dvec2(x + column, y + 4.), &text);
            self.draw_text.color = DIM;
            self.draw_text.draw_abs(cx, dvec2(x, y + 17.), &detail);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}
