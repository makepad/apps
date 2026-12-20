//! Standalone host. Leaves are real MpTerm widgets. An embedded terminal
//! never constructs this widget, its sampler, or its shortcut dispatcher.
use super::*;
use crate::scifi_theme::{ScifiPreset, VfxLevel};
use crate::telemetry::{Sampler, Snapshot};
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.CommandDeckBase = #(CommandDeck::register_widget(vm))
    mod.widgets.CommandDeck = set_type_default() do mod.widgets.CommandDeckBase {
        width: Fill
        height: Fill
        flow: Overlay
        row_align: Align{y: 0.5}
        padding: Inset{}
        draw_label +: {
            text_style: theme.font_code{font_size: 8.5}
            text_overflow: Ellipsis
            max_lines: 1
        }
        draw_heading +: {
            text_style: theme.font_bold{font_size: 9.0}
            text_overflow: Ellipsis
            max_lines: 1
        }
        glass +: {}
        trace +: {}
    }
}

type Id = usize;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Axis { Right, Down }

enum Tree {
    Pane(Id),
    Split { id: Id, axis: Axis, ratio: f64, a: Box<Tree>, b: Box<Tree> },
}

impl Tree {
    fn first(&self) -> Id {
        match self { Self::Pane(id) => *id, Self::Split { a, .. } => a.first() }
    }

    fn split(&mut self, current: Id, id: Id, axis: Axis) -> bool {
        match self {
            Self::Pane(old) if *old == current => {
                *self = Self::Split { id, axis, ratio: 0.5,
                    a: Box::new(Self::Pane(current)), b: Box::new(Self::Pane(id)) };
                true
            }
            Self::Split { a, b, .. } => a.split(current, id, axis) || b.split(current, id, axis),
            _ => false,
        }
    }

    fn close(&mut self, current: Id) -> Option<Id> {
        let Self::Split { a, b, .. } = self else { return None };
        let other = if matches!(**a, Self::Pane(id) if id == current) { b }
            else if matches!(**b, Self::Pane(id) if id == current) { a }
            else { return a.close(current).or_else(|| b.close(current)) };
        *self = std::mem::replace(other, Self::Pane(current));
        Some(self.first())
    }

    fn resize(&mut self, slider: Id, fraction: f64) {
        if let Self::Split { id, ratio, a, b, .. } = self {
            if *id == slider { *ratio = fraction.clamp(0.1, 0.9); }
            else { a.resize(slider, fraction); b.resize(slider, fraction); }
        }
    }

    fn layout(&self, r: Rect, panes: &mut Vec<(Id, Rect)>, handles: &mut Vec<Handle>) {
        match self {
            Self::Pane(id) => panes.push((*id, r)),
            Self::Split { id, axis, ratio, a, b } => {
                let (x, y, w, h) = (r.pos.x, r.pos.y, r.size.x, r.size.y);
                let (first, line, second) = if *axis == Axis::Right {
                    let u = (w - 6.0).max(0.0);
                    let cut = (u * ratio).round();
                    (rect(x,y,cut,h), rect(x+cut,y,6.0,h), rect(x+cut+6.0,y,u-cut,h))
                } else {
                    let u = (h - 6.0).max(0.0);
                    let cut = (u * ratio).round();
                    (rect(x,y,w,cut), rect(x,y+cut,w,6.0), rect(x,y+cut+6.0,w,u-cut))
                };
                handles.push(Handle { area: line, action: DeckAction::Resize(*id, *axis, r) });
                a.layout(first, panes, handles);
                b.layout(second, panes, handles);
            }
        }
    }
}

struct Tab {
    tree: Tree,
    active: Id,
}

#[derive(Default)]
struct Workspace {
    tabs: Vec<Tab>,
    current: usize,
    serial: Id,
}

impl Workspace {
    fn active(&self) -> Id { self.tabs[self.current].active }

    fn add(&mut self, split: Option<Axis>) -> Id {
        self.serial += 1;
        let id = self.serial;
        if let Some(axis) = split {
            let tab = &mut self.tabs[self.current];
            let found = tab.tree.split(tab.active, id, axis);
            debug_assert!(found);
            tab.active = id;
        } else {
            self.current = self.tabs.len();
            self.tabs.push(Tab { tree: Tree::Pane(id), active: id });
        }
        id
    }

    fn close(&mut self) -> Id {
        let tab = &mut self.tabs[self.current];
        let old = tab.active;
        if let Some(other) = tab.tree.close(old) {
            tab.active = other;
        } else {
            self.tabs.remove(self.current);
            self.current = self.current.min(self.tabs.len().saturating_sub(1));
        }
        old
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum DeckAction {
    Add(Option<Axis>), Close, Tab(usize), Resize(Id, Axis, Rect), Zoom(i32),
    Find, Next(bool), Palette, Preset(ScifiPreset), Cycle, Stealth,
    Intensity(VfxLevel), Level, Toggle(Layer), Hud, Jump(bool), Go(u64),
    Clear, Copy, Inspect(u32), Swatch(usize), Dismiss,
}

fn shortcut(key: KeyCode, mods: &KeyModifiers) -> Option<DeckAction> {
    use DeckAction::*;
    use KeyCode::*;
    if !(mods.control || mods.logo) || mods.alt { return None; }
    match key {
        Equals | NumpadAdd => return Some(Zoom(1)),
        Minus | NumpadSubtract => return Some(Zoom(-1)),
        Key0 | Numpad0 => return Some(Zoom(0)),
        _ if !mods.shift => return None,
        _ => {}
    }
    Some(match key {
        KeyT => Add(None), KeyW => Close, KeyD => Add(Some(Axis::Right)), KeyE => Add(Some(Axis::Down)),
        KeyF => Find, KeyP => Palette, KeyI => Toggle(Layer::Drawer), KeyH => Hud,
        KeyX => Stealth, KeyK => Cycle, ArrowUp => Jump(true), ArrowDown => Jump(false),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Handle {
    area: Rect,
    action: DeckAction,
}

#[derive(Default, PartialEq)]
enum Popup { #[default] Closed, Search, Palette }

#[derive(Script, ScriptHook, Widget)]
pub struct CommandDeck {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[layout] layout: Layout,
    #[live] row_align: Align,
    #[redraw] #[rust] area: Area,
    #[live] draw_label: DrawText,
    #[live] draw_heading: DrawText,
    #[live] glass: DrawScifiGlow,
    #[live] trace: DrawScifiScope,
    #[rust] preview: bool,
    #[rust] workspace: Workspace,
    #[rust] terminals: HashMap<Id, WidgetRef>,
    #[rust] panes: Vec<(Id, Rect)>,
    #[rust] handles: Vec<Handle>,
    #[rust] hover: Option<DeckAction>,
    #[rust] drag: Option<DeckAction>,
    #[rust] focus_pending: bool,
    #[rust] cinema: Cinema,
    #[rust] previous: ScifiPreset,
    #[rust] zoom: i32,
    #[rust] zen: bool,
    #[rust] popup: Popup,
    #[rust] query: String,
    #[rust] choice: usize,
    #[rust] menu: Vec<(String, DeckAction)>,
    #[rust] drawer: bool,
    #[rust] suspended: bool,
    #[rust] timer: Timer,
    #[rust] sampler: Option<Sampler>,
    #[rust] snapshot: Arc<Snapshot>,
    #[rust] prior: Arc<Snapshot>,
    #[rust] sample_time: Option<f64>,
    #[rust] frame: NextFrame,
    #[rust] process_rows: Vec<(usize, usize)>,
    #[rust] shell: u32,
    #[rust] pwd_sample: Option<(u32, Option<f64>)>,
    #[rust] selected: Option<u32>,
    #[rust] process_offset: usize,
    #[rust] command_offset: usize,
    #[rust] proc_rect: Rect,
    #[rust] log_rect: Rect,
    #[rust] samples: [Vec2f; 32],
    #[rust] valid: usize,
    #[rust] prior_cpu: HashMap<u32, f32>,
    #[rust] scratch: String,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { pos: dvec2(x, y), size: dvec2(w.max(0.0), h.max(0.0)) }
}

impl CommandDeck {
    pub fn initialize(&mut self, cx: &mut Cx, cwd: Option<PathBuf>, command: Option<String>) {
        self.preview = command.is_some();
        if self.workspace.tabs.is_empty() {
            self.add(cx, None, cwd, command);
        }
    }

    pub fn active(&self) -> WidgetRef {
        if self.workspace.tabs.is_empty() { return WidgetRef::empty(); }
        self.terminals[&self.workspace.active()].clone()
    }

    pub fn preview_file(&mut self, cx: &mut Cx, cwd: Option<PathBuf>, command: String) {
        self.preview = true;
        self.dismiss();
        if !self.timer.is_empty() {
            cx.stop_timer(self.timer);
            self.timer = Timer::empty();
        }
        self.sampler = None;
        if let Some(mut t) = self.active().borrow_mut::<MpTerm>() {
            t.scifi_mode = false;
            t.restart_with(cx, cwd, Some(command));
        }
        self.redraw(cx);
    }

    fn add(&mut self, cx: &mut Cx, split: Option<Axis>, cwd: Option<PathBuf>, command: Option<String>) {
        let widget = cx.with_vm(|vm| {
            let value = script_eval!(vm, { use mod.widgets.* MpTerm{focus_on_first_draw: false} });
            WidgetRef::script_from_value(vm, value)
        });
        if let Some(mut term) = widget.borrow_mut::<MpTerm>() {
            term.scifi_mode = !self.preview;
            term.cwd = cwd;
            term.command = command;
            term.effects.meter.last = Some(cx.seconds_since_app_start());
        }
        let id = self.workspace.add(split);
        self.terminals.insert(id, widget);
        self.focus_pending = true;
    }

    fn focus(&mut self, cx: &mut Cx) {
        self.selected = None;
        self.command_offset = 0;
        self.process_offset = 0;
        let id = self.workspace.active();
        for (&key, widget) in &self.terminals {
            if let Some(mut term) = widget.borrow_mut::<MpTerm>() {
                term.effects.inactive = key != id;
                if key != id { term.cancel_gestures(cx); }
            }
        }
        if let Some(t) = self.active().borrow::<MpTerm>() {
            if let Some(path) = t.cwd.as_deref() { makepad_wm_api::set_cwd(cx, path); }
            let title = t.session.as_ref().map(|s| s.terminal.title.as_str())
                .filter(|s| !s.is_empty()).unwrap_or("terminal");
            makepad_wm_api::set_title(cx, title);
            cx.widget_action(self.uid, MpTermAction::TitleChanged(title.into()));
            cx.widget_action(self.uid, MpTermAction::PwdChanged(String::new()));
        }
        self.focus_pending = true;
        self.redraw(cx);
    }

    fn dismiss(&mut self) {
        if self.popup == Popup::Search {
            if let Some(mut term) = self.active().borrow_mut::<MpTerm>() {
                term.effects.history.search = Default::default();
            }
        }
        self.popup = Popup::Closed;
        self.query.clear();
        self.choice = 0;
    }

    fn query_changed(&mut self) {
        self.choice = 0;
        if self.popup == Popup::Palette {
            self.menu.clear();
            let query = self.query.to_ascii_lowercase();
            let mut item = |name: String, action| {
                if name.to_ascii_lowercase().contains(&query) { self.menu.push((name, action)); }
            };
            for p in ScifiPreset::ALL { item(format!("Preset    {}", p.name()), DeckAction::Preset(p)); }
            for l in VfxLevel::ALL { item(format!("VFX       {}", l.name()), DeckAction::Intensity(l)); }
            for layer in Layer::ALL {
                let on = if self.cinema.enabled(layer) { "ON " } else { "OFF" };
                item(format!("{on}       {}", layer.name()), DeckAction::Toggle(layer));
            }
            for (name, action) in [
                ("New tab", DeckAction::Add(None)), ("Split right", DeckAction::Add(Some(Axis::Right))),
                ("Split down", DeckAction::Add(Some(Axis::Down))), ("Zoom in", DeckAction::Zoom(1)),
                ("Zoom out", DeckAction::Zoom(-1)), ("Reset zoom", DeckAction::Zoom(0)),
                ("Find in scrollback", DeckAction::Find), ("Toggle HUD", DeckAction::Hud),
                ("Copy last output", DeckAction::Copy), ("Clear scrollback", DeckAction::Clear),
                ("Close pane", DeckAction::Close),
            ] { item(name.into(), action); }
        } else if let Some(mut t) = self.active().borrow_mut::<MpTerm>() {
            let term = &mut *t;
            let search = &mut term.effects.history.search;
            search.query = self.query.to_ascii_lowercase();
            search.hits.clear();
            if let Some(s) = &term.session { search.update(s.terminal.screen(), 0); }
            if let Some(hit) = search.hits.get(search.current).copied() { term.jump(hit.row); }
        }
    }

    fn act(&mut self, cx: &mut Cx, action: DeckAction) {
        use DeckAction::*;
        let widget = self.active();
        if !matches!(action, Next(_)) { self.dismiss(); }
        match action {
            Add(split) => {
                let cwd = widget.borrow::<MpTerm>().and_then(|t| t.cwd.clone());
                self.add(cx, split, cwd, None);
                self.focus(cx);
            }
            Close => {
                self.terminals.remove(&self.workspace.close());
                if self.workspace.tabs.is_empty() { cx.quit(); return; }
                self.focus(cx);
            }
            Tab(index) => {
                if index < self.workspace.tabs.len() {
                    self.workspace.current = index;
                    self.focus(cx);
                }
            }
            Resize(..) => self.drag = Some(action),
            Zoom(delta) => self.zoom = if delta == 0 { 0 } else { (self.zoom + delta).clamp(-5, 10) },
            Find | Palette => {
                self.popup = if action == Find { Popup::Search } else { Popup::Palette };
                self.query_changed();
            }
            Next(back) => {
                if let Some(mut t) = widget.borrow_mut::<MpTerm>() {
                    let search = &mut t.effects.history.search;
                    search.step(back);
                    if let Some(s) = search.hits.get(search.current).copied() { t.jump(s.row); }
                }
            }
            Preset(p) => self.cinema.preset = p,
            Cycle => self.cinema.preset = self.cinema.preset.next(),
            Stealth => {
                if self.cinema.preset == ScifiPreset::Stealth {
                    self.cinema.preset = self.previous;
                } else {
                    self.previous = self.cinema.preset;
                    self.cinema.preset = ScifiPreset::Stealth;
                }
            }
            Intensity(level) => self.cinema.level = level,
            Level => self.cinema.level = self.cinema.level.next(),
            Toggle(layer) => self.cinema.toggle(layer),
            Hud => self.zen = !self.zen,
            Inspect(pid) => self.selected = (self.selected != Some(pid)).then_some(pid),
            Dismiss => {}
            _ => if let Some(mut t) = widget.borrow_mut::<MpTerm>() {
                let term = &mut *t;
                let Some(session) = term.session.as_mut() else { return };
                let screen = session.terminal.screen_mut();
                let history = &mut term.effects.history;
                match action {
                    Go(row) => term.jump(row),
                    Jump(back) => {
                        let top = screen.absolute_of_virtual(screen.scrollback.len().saturating_sub(term.effects.target as usize));
                        if let Some(row) = history.adjacent_output(top, back) { term.jump(row); }
                        else if !back { term.effects.target = 0.0; }
                    }
                    Clear => {
                        screen.evicted += screen.scrollback.len() as u64;
                        screen.scrollback.clear();
                        history.update(screen, screen.max_scrollback == 0, cx.seconds_since_app_start(), true);
                        term.scroll_to_bottom();
                    }
                    Copy => if let Some(out) = history.copy_output(screen) { cx.copy_to_clipboard(&out); },
                    Swatch(i) => {
                        let c = session.terminal.palette[i];
                        cx.copy_to_clipboard(&format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b));
                    }
                    _ => {}
                }
            }
        }
        self.redraw(cx);
    }

    fn keyboard(&mut self, cx: &mut Cx, event: &Event) -> bool {
        if let Event::KeyDown(e) = event {
            if let Some(action) = shortcut(e.key_code, &e.modifiers) {
                if !e.is_repeat || matches!(action, DeckAction::Zoom(_) | DeckAction::Jump(_)) {
                    self.act(cx, action);
                }
                return true;
            }
        }
        if self.popup == Popup::Closed { return false; }
        match event {
            Event::KeyDown(e) => {
                let count = self.menu.len().max(1);
                match e.key_code {
                    KeyCode::Escape => self.dismiss(),
                    KeyCode::Backspace => { self.query.pop(); self.query_changed(); }
                    KeyCode::ReturnKey | KeyCode::NumpadEnter => {
                        if self.popup == Popup::Search { self.act(cx, DeckAction::Next(e.modifiers.shift)); }
                        else if let Some((_, action)) = self.menu.get(self.choice) { self.act(cx, *action); }
                    }
                    KeyCode::ArrowDown | KeyCode::ArrowUp => {
                        let back = e.key_code == KeyCode::ArrowUp;
                        if self.popup == Popup::Search { self.act(cx, DeckAction::Next(back)); }
                        else { self.choice = (self.choice + if back { count - 1 } else { 1 }) % count; }
                    }
                    _ => {}
                }
            }
            Event::TextInput(e) => {
                if e.replace_last { self.query.pop(); }
                self.query.extend(e.input.chars().filter(|c| !c.is_control()));
                self.query_changed();
            }
            Event::KeyUp(_) | Event::TextCopy(_) | Event::TextCut(_) => {}
            _ => return false,
        }
        self.redraw(cx);
        true
    }
}

impl CommandDeck {
    fn sample(&mut self, cx: &mut Cx, event: &Event) {
        match event {
            Event::WindowLostFocus(_) | Event::Background => self.suspended = true,
            Event::WindowGotFocus(_) | Event::Foreground => self.suspended = false,
            _ => {}
        }
        let now = cx.seconds_since_app_start();
        if self.timer.is_event(event).is_some() && !self.suspended {
            let mut active = false;
            for w in self.terminals.values() {
                if let Some(mut t) = w.borrow_mut::<MpTerm>() {
                    let fx = &mut t.effects;
                    active |= fx.meter.bytes > 0 || fx.meter.keys > 0
                        || fx.meter.samples.iter().any(|r| r.kb > 0.0 || r.keys > 0.0);
                    fx.meter.tick(now);
                    fx.history.settle(now);
                }
            }
            if self.drawer {
                if let Some(worker) = &self.sampler {
                    let key = self.active().borrow::<MpTerm>().and_then(|t| {
                        let s = t.session.as_ref()?;
                        (s.child_pid() > 0 && !s.exited && s.terminal.pwd.is_empty())
                            .then_some((s.child_pid() as u32, t.effects.submit))
                    });
                    worker.request(key.filter(|_| key != self.pwd_sample).map(|k| k.0));
                    self.pwd_sample = key;
                }
            }
            if active { self.redraw(cx); }
        }
        if self.frame.is_event(event).is_some() { self.redraw(cx); }
        if matches!(event, Event::Signal) {
            if let Some(sample) = self.sampler.as_ref().and_then(|s| s.samples.try_recv().ok()) {
                if let Some((pid, cwd)) = &sample.cwd {
                    if let Some(mut t) = self.active().borrow_mut::<MpTerm>() {
                        if t.child_pid() == Some(*pid as i32) && t.session.as_ref().is_some_and(|s| s.terminal.pwd.is_empty())
                            && t.cwd.as_ref() != Some(cwd) {
                            t.cwd = Some(cwd.clone());
                            makepad_wm_api::set_cwd(cx, cwd);
                            cx.widget_action(self.uid, MpTermAction::PwdChanged(cwd.display().to_string()));
                        }
                    }
                }
                self.prior = std::mem::replace(&mut self.snapshot, sample);
                self.process_rows = self.snapshot.rows(self.shell);
                self.prior_cpu.clear();
                self.prior_cpu.extend(self.prior.processes.iter().filter_map(|p| p.cpu.map(|cpu| (p.pid, cpu))));
                self.valid = (self.valid+1).min(self.samples.len());
                self.samples.rotate_left(1);
                self.samples[31] = vec2(self.snapshot.cpu.unwrap_or(0.0) / 100.0,
                    self.snapshot.used as f32 / self.snapshot.total.max(1) as f32);
                self.sample_time = Some(now);
                if self.drawer { self.redraw(cx); }
            }
        }
    }

    fn chrome_event(&mut self, cx: &mut Cx, event: &Event) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) => {
                let action = self.handles.iter().rev().find(|h| h.area.contains(e.abs)).map(|h| h.action);
                if let Some(action) = action { self.act(cx, action); }
                else if self.popup != Popup::Closed { self.act(cx, DeckAction::Dismiss); }
            }
            Hit::FingerMove(e) => {
                if let Some(DeckAction::Resize(id, axis, parent)) = self.drag {
                    let local = e.abs - parent.pos;
                    let fraction = if axis == Axis::Right { (local.x-3.0)/(parent.size.x-6.0).max(1.0) }
                        else { (local.y-3.0)/(parent.size.y-6.0).max(1.0) };
                    self.workspace.tabs[self.workspace.current].tree.resize(id, fraction);
                    self.redraw(cx);
                }
            }
            Hit::FingerUp(_) => { self.drag = None; }
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                let hit = self.handles.iter().rev().find(|h| h.area.contains(e.abs)).map(|h| h.action);
                cx.set_cursor(match hit {
                    Some(DeckAction::Resize(_, Axis::Right, _)) => MouseCursor::ColResize,
                    Some(DeckAction::Resize(_, Axis::Down, _)) => MouseCursor::RowResize,
                    Some(_) => MouseCursor::Hand,
                    None => MouseCursor::Default,
                });
                if self.hover != hit { self.hover = hit; self.redraw(cx); }
            }
            Hit::FingerHoverOut(_) => {
                if self.hover.take().is_some() { self.redraw(cx); }
            }
            Hit::FingerScroll(e) => {
                let down = e.scroll.y > 0.0;
                let step = |at: usize| if down { at.saturating_add(1) } else { at.saturating_sub(1) };
                if self.popup == Popup::Palette {
                    self.choice = step(self.choice).min(self.menu.len().saturating_sub(1));
                } else if self.drawer && self.proc_rect.contains(e.abs) {
                    self.process_offset = step(self.process_offset);
                } else if self.drawer && self.log_rect.contains(e.abs) {
                    self.command_offset = step(self.command_offset);
                }
                self.redraw(cx);
            }
            _ => {}
        }
    }
}

impl Widget for CommandDeck {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.workspace.tabs.is_empty() { return; }
        if self.preview {
            self.active().handle_event(cx, event, scope);
            return;
        }
        self.sample(cx, event);
        if self.keyboard(cx, event) { return; }
        if matches!(event, Event::WindowLostFocus(_) | Event::Background | Event::WindowGotFocus(_) | Event::Foreground) {
            self.redraw(cx);
        }
        let modal = self.popup != Popup::Closed;
        if modal || self.drag.is_some() {
            self.chrome_event(cx, event);
            if matches!(event, Event::MouseDown(_) | Event::MouseMove(_) | Event::MouseUp(_)
                | Event::TouchUpdate(_) | Event::Scroll(_)) { return; }
        }
        // Hidden sessions also drain PTYs, finish timers and release focus.
        if matches!(event, Event::Signal | Event::KeyFocusLost(_) | Event::Timer(_)) {
            for w in self.terminals.values() { w.handle_event(cx, event, scope); }
            return;
        }
        let mut focus = None;
        for &(id, _) in &self.panes {
            let Some(widget) = self.terminals.get(&id) else { continue };
            widget.handle_event(cx, event, scope);
            if matches!(event, Event::MouseDown(_) | Event::TouchUpdate(_)) && id != self.workspace.active()
                && widget.borrow::<MpTerm>().is_some_and(|t| cx.next_key_focus() == t.focus_area()) {
                focus = Some(id);
            }
        }
        if let Some(id) = focus {
            self.workspace.tabs[self.workspace.current].active = id;
            self.focus(cx);
        }
        if !modal && self.drag.is_none() { self.chrome_event(cx, event); }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if self.workspace.tabs.is_empty() { return DrawStep::done(); }
        cx.begin_turtle(walk, self.layout);
        let r = cx.turtle().rect();
        let hud = !self.preview && !self.zen;
        let drawer = hud && r.size.x >= 920.0 && r.size.y >= 406.0 && self.cinema.enabled(Layer::Drawer);
        if drawer && !self.drawer {
            if self.sampler.is_none() {
                match Sampler::new() {
                    Ok(worker) => self.sampler = Some(worker),
                    Err(e) => error!("terminal telemetry unavailable: {}", e),
                }
            }
            if let Some(worker) = &self.sampler { worker.request(None); }
        }
        self.drawer = drawer;
        if !self.preview && self.timer.is_empty() { self.timer = cx.start_interval(1.0); }
        let (bar, bottom) = if hud { (30.0, 22.0) } else { (0.0, 0.0) };
        let side = if drawer { 260.0 } else { 0.0 };
        let content = rect(r.pos.x, r.pos.y+bar, r.size.x-side, r.size.y-bar-bottom);
        self.panes.clear();
        self.handles.clear();
        self.workspace.tabs[self.workspace.current].tree.layout(content, &mut self.panes, &mut self.handles);
        let active = self.workspace.active();
        for &(id, bounds) in &self.panes {
            let w = &self.terminals[&id];
            if let Some(mut term) = w.borrow_mut::<MpTerm>() {
                term.configure(self.cinema, id == active);
                term.effects.suspended = self.suspended;
                term.set_presentation_font_scale(cx, 1.0 + self.zoom as f64 * 0.1);
            }
            w.draw_walk_all(cx, scope, Walk::abs_rect(bounds));
        }
        let widget = self.active();
        if self.focus_pending {
            if let Some(mut term) = widget.borrow_mut::<MpTerm>() { term.take_key_focus(cx); }
            self.focus_pending = false;
        }
        if !self.preview {
            self.glass.new_draw_call(cx);
            self.draw_label.new_draw_call(cx);
            self.draw_heading.new_draw_call(cx);
            self.dividers(cx);
            if let Some(t) = widget.borrow::<MpTerm>() {
                if hud {
                    self.bar(cx, r, &t);
                    self.status(cx, r, &t);
                    if drawer { self.instruments(cx, rect(r.pos.x+content.size.x, content.pos.y, side, content.size.y), &t); }
                }
                if self.popup != Popup::Closed { self.overlay(cx, content, &t); }
            }
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

fn alpha(mut color: Vec4f, a: f32) -> Vec4f { color.w = a; color }

fn modes(term: &MpTerm) -> [(&'static str, bool); 4] {
    let tty = term.session.as_ref().map(|s| &s.terminal);
    [
        ("ALT", tty.is_some_and(|t| t.active == ActiveScreen::Alternate)),
        ("KITTY", tty.is_some_and(|t| t.kitty_flags() != 0)),
        ("MOUSE", term.mouse_tracking().0 != MouseTracking::None),
        ("PASTE", tty.is_some_and(|t| t.modes.get(Mode::BracketedPaste))),
    ]
}

impl CommandDeck {
    fn accent(&self) -> Vec4f { MpTerm::rgb_to_vec4(self.cinema.preset.colors().accent, 1.0) }
    fn ink(&self, index: usize) -> Vec4f { MpTerm::rgb_to_vec4(self.cinema.preset.colors().ansi[index], 1.0) }
    fn muted(&self) -> Vec4f { alpha(self.ink(7), 0.62) }

    fn fill(&mut self, cx: &mut Cx2d, r: Rect, color: Vec4f) {
        self.glass.paint(cx, r, color, 4.0, 0.0);
    }

    fn label(&mut self, cx: &mut Cx2d, r: Rect, value: &str, color: Vec4f, x: f64, bold: bool) {
        if r.size.x < 6.0 || value.is_empty() { return; }
        let pen = if bold { &mut self.draw_heading } else { &mut self.draw_label };
        pen.color = color;
        let line = pen.layout(cx, 0.0, 0.0, Some(r.size.x as f32), false, Align { x, ..self.row_align }, value);
        let h = line.size_in_lpxs.height as f64;
        let y = r.pos.y + (r.size.y - h) * self.row_align.y;
        pen.draw_walk_laidout(cx, Walk::abs_rect(rect(r.pos.x,y.round(),r.size.x,h)), &line);
    }

    fn figure(&mut self, cx: &mut Cx2d, area: Rect, color: Vec4f, align: f64, value: std::fmt::Arguments<'_>) {
        use std::fmt::Write;
        let mut text = std::mem::take(&mut self.scratch);
        text.clear();
        text.write_fmt(value).unwrap();
        self.label(cx, area, &text, color, align, false);
        self.scratch = text;
    }

    fn button(&mut self, cx: &mut Cx2d, area: Rect, name: &str, action: DeckAction, on: bool) {
        self.handles.push(Handle { area, action });
        let hover = self.hover == Some(action);
        let accent = self.accent();
        let ink = if hover || on { accent } else { self.ink(7) };
        let strength = if hover { 0.6 } else if on { 0.39 } else { 0.15 };
        self.glass.paint(cx, area, alpha(ink, strength), 2.0, 0.0);
        self.label(cx, area, name, ink, 0.5, true);
    }

    fn dividers(&mut self, cx: &mut Cx2d) {
        if self.panes.len() == 1 { return; }
        let accent = self.accent();
        for index in 0..self.panes.len() {
            let (id, r) = self.panes[index];
            if id == self.workspace.active() {
                let (x, y, w, h) = (r.pos.x, r.pos.y, r.size.x, r.size.y);
                for edge in [rect(x,y,w,1.0), rect(x,y,1.0,h), rect(x+w-1.0,y,1.0,h), rect(x,y+h-1.0,w,1.0)] {
                    self.fill(cx, edge, alpha(accent, 0.50));
                }
            } else {
                self.fill(cx, r, alpha(self.ink(0), 0.32));
            }
        }
        for index in 0..self.handles.len() {
            let Handle { area: r, action } = self.handles[index];
            let line = if r.size.x == 6.0 { rect(r.pos.x+2.0,r.pos.y,2.0,r.size.y) }
                else { rect(r.pos.x,r.pos.y+2.0,r.size.x,2.0) };
            let hot = self.hover == Some(action) || self.drag.is_some();
            self.fill(cx, r, self.ink(0));
            self.fill(cx, line, alpha(accent, if hot { 1.0 } else { 0.27 }));
        }
    }

    fn scope(&mut self, cx: &mut Cx2d, area: Rect, meter: Option<&StreamMeter>) {
        let n = if meter.is_some() { 64 } else { self.samples.len() };
        let dx = area.size.x / (n - 1) as f64;
        let secondary = MpTerm::rgb_to_vec4(self.cinema.preset.colors().secondary, 1.0);
        let point = |index: usize| {
            if let Some(m) = meter {
                let s = m.samples[(m.next + index) % n];
                vec2(0.82 - 0.73*(s.kb*100.0).ln_1p().min(12.0)/12.0,
                    0.92 - 0.62*(s.keys/480.0).min(1.0))
            } else {
                let s = self.samples[index];
                vec2(0.94 - s.x*0.88, 0.94 - s.y*0.88)
            }
        };
        self.trace.new_draw_call(cx);
        let valid = meter.map_or(self.valid, |m| m.valid);
        let mut last = point(0);
        for i in 1..n {
            let next = point(i);
            let light = if i <= n - valid { 0.0 } else { 0.3 + 0.7*i as f32/n as f32 };
            self.trace.first = alpha(self.accent(), light);
            self.trace.second = alpha(secondary, light*0.87);
            self.trace.samples = vec4(last.x, next.x, last.y, next.y);
            self.trace.phase = i as f32;
            self.trace.draw_abs(cx, rect(area.pos.x+(i-1) as f64*dx, area.pos.y, dx, area.size.y));
            last = next;
        }
    }

    fn bar(&mut self, cx: &mut Cx2d, r: Rect, t: &MpTerm) {
        let (x, y, w) = (r.pos.x, r.pos.y, r.size.x);
        let accent = self.accent();
        self.fill(cx, rect(x,y,w,30.0), self.ink(0));
        self.fill(cx, rect(x,y+29.0,w,1.0), alpha(accent, 0.26));
        let mut right = x+w-7.0;
        for (name, action, width, on) in [
            ("DECK", DeckAction::Palette, 49.0, self.popup == Popup::Palette),
            ("SYS", DeckAction::Toggle(Layer::Drawer), 39.0, self.drawer),
            ("FIND", DeckAction::Find, 45.0, self.popup == Popup::Search),
            ("SPLIT ↓", DeckAction::Add(Some(Axis::Down)), 59.0, false),
            ("SPLIT →", DeckAction::Add(Some(Axis::Right)), 59.0, false),
            (self.cinema.level.name(), DeckAction::Level, 82.0, false),
            (self.cinema.preset.name(), DeckAction::Cycle, 74.0, true),
        ] {
            if right - width < x+120.0 { break; }
            right -= width;
            self.button(cx, rect(right,y+5.0,width,20.0), name, action, on);
            right -= 5.0;
        }
        if right > x+330.0 {
            self.scope(cx, rect(right-112.0,y+4.0,103.0,21.0), Some(&t.effects.meter));
            right -= 123.0;
        }
        let available = (right-x-42.0).max(0.0);
        let slots = ((available/56.0) as usize).max(1);
        let start = (self.workspace.current+1).saturating_sub(slots);
        let mut left = x+7.0;
        if start > 0 {
            self.button(cx, rect(left,y+5.0,18.0,20.0), "‹", DeckAction::Tab(start-1), false);
            left += 21.0;
        }
        let count = self.workspace.tabs.len().min(slots);
        let more = start+count < self.workspace.tabs.len();
        let width = ((right-left-32.0-if more { 21.0 } else { 0.0 })/count as f64).clamp(20.0, 82.0);
        for i in start..start+count {
            let id = self.workspace.tabs[i].active;
            let on = i == self.workspace.current;
            let now = cx.seconds_since_app_start();
            let activity = self.terminals[&id].borrow::<MpTerm>()
                .map_or(0.0, |p| decay(p.effects.meter.changed, now, 0.95));
            let hit = DeckAction::Tab(i);
            let area = rect(left,y+2.0,width-2.0,27.0);
            self.handles.push(Handle { area, action: hit });
            if on || self.hover == Some(hit) {
                self.fill(cx, area, alpha(accent, if on { 0.11 } else { 0.055 }));
                self.fill(cx, rect(left,y+28.0,width-2.0,2.0), alpha(accent, if on { 1.0 } else { 0.34 }));
            }
            self.fill(cx, rect(left+6.0,y+13.0,4.0,4.0), alpha(self.ink(2),0.26+activity*0.74));
            self.glass.paint(cx, rect(left,y+7.0,16.0,16.0), alpha(self.ink(2),activity*0.48), 0.0, 0.0);
            let name = if width >= 71.0 { format!("TTY {:02}", i+1) } else { format!("{:02}", i+1) };
            self.label(cx, rect(left+14.0,y,width-16.0,30.0), &name, if on { accent } else { self.muted() }, 0.0, false);
            left += width;
        }
        if more {
            self.button(cx, rect(left,y+5.0,18.0,20.0), "›", DeckAction::Tab(start+count), false);
            left += 21.0;
        }
        self.button(cx, rect(left,y+5.0,23.0,20.0), "+", DeckAction::Add(None), false);
        left += 35.0;
        let sample = self.snapshot.clone();
        let title = t.session.as_ref().map_or("", |s| s.terminal.title.as_str());
        let title = if title.is_empty() && t.child_pid() == Some(self.shell as i32) {
            self.process_rows.iter().take_while(|(_,depth)| *depth > 0).last()
                .map_or("", |&(i, _)| sample.processes[i].name.as_str())
        } else { title };
        let cwd = t.cwd.as_deref().and_then(Path::to_str).unwrap_or("");
        if !title.is_empty() {
            let width = ((right-left)*0.40).clamp(0.0, 110.0).min(8.0*title.chars().count() as f64+10.0);
            self.label(cx, rect(left,y,width,30.0), title, self.ink(7), 0.0, false);
            left += width;
        }
        self.label(cx, rect(left,y,right-left,30.0), cwd, self.muted(), 0.0, false);
    }

    fn badges(&mut self, cx: &mut Cx2d, t: &MpTerm, x: f64, y: f64) {
        for (i, (name, active)) in modes(t).into_iter().enumerate() {
            let r = rect(x+49.0*i as f64, y, 46.0, 16.0);
            let ink = if active { self.accent() } else { alpha(self.ink(7), 0.43) };
            self.fill(cx, r, alpha(ink, if active { 0.12 } else { 0.04 }));
            self.label(cx, r, name, ink, 0.5, false);
        }
    }

    fn status(&mut self, cx: &mut Cx2d, r: Rect, t: &MpTerm) {
        let (x, y, w) = (r.pos.x, r.pos.y+r.size.y-22.0, r.size.x);
        self.fill(cx, rect(x,y,w,22.0), self.ink(0));
        self.fill(cx, rect(x,y,w,1.0), alpha(self.accent(), 0.22));
        let (cols, rows) = t.grid().unwrap_or_default();
        let position = if t.view_offset > 0 { format!("-{}L",t.view_offset) } else { "LIVE".to_owned() };
        let last = t.effects.history.blocks.back().and_then(|b| b.duration).map_or(String::new(), |d| format!("  {d:.2}s"));
        let status = format!("{cols}×{rows}   {position}   {:.2} KB/s{last}", t.effects.meter.latest().kb);
        self.label(cx, rect(x+10.0,y,(w-16.0).min(282.0),22.0), &status, self.accent(), 0.0, false);
        if w >= 502.0 { self.badges(cx, t, x+292.0, y+3.0); }
        if w >= 710.0 {
            self.label(cx, rect(x+494.0,y,w-506.0,22.0),
                if w >= 910.0 { "CMD/CTRL + SHIFT    T TAB   D/E SPLIT   F FIND   P DECK   H HUD" }
                else { "CMD/CTRL + SHIFT + P  DECK" }, self.muted(), 1.0, false);
        }
    }
}

impl CommandDeck {
    fn section(&mut self, cx: &mut Cx2d, x: f64, y: f64, name: &str, detail: &str) {
        self.fill(cx, rect(x,y+8.0,3.0,8.0), self.accent());
        self.label(cx, rect(x+10.0,y,142.0,24.0), name, self.accent(), 0.0, true);
        self.label(cx, rect(x+148.0,y,88.0,24.0), detail, self.muted(), 1.0, false);
        self.fill(cx, rect(x,y+23.0,236.0,1.0), alpha(self.accent(),0.18));
    }

    fn instruments(&mut self, cx: &mut Cx2d, r: Rect, term: &MpTerm) {
        let now = cx.seconds_since_app_start();
        let x = r.pos.x + 12.0;
        let y = r.pos.y + 3.0;
        let accent = self.accent();
        let secondary = MpTerm::rgb_to_vec4(self.cinema.preset.colors().secondary, 1.0);
        let snap = self.snapshot.clone();
        let shell = term.child_pid().unwrap_or(0).max(0) as u32;
        if self.shell != shell {
            self.shell = shell;
            self.process_rows = snap.rows(shell);
        }
        let recent = decay(term.effects.meter.changed, now, 2.0) + decay(term.effects.key, now, 2.0);
        let transition = if self.suspended || self.cinema.intensity() == 0.0 || recent == 0.0 { 0.0 }
            else { decay(self.sample_time, now, 0.25).powi(2) };
        if transition > 0.0 { self.frame = cx.new_next_frame(); }
        let mix = |prior: f32, next: f32| next + (prior-next)*transition;
        let ram = |s: &Snapshot| s.used as f32 / s.total.max(1) as f32;
        self.fill(cx, r, self.ink(0));
        self.fill(cx, r, alpha(accent, 0.027));
        self.fill(cx, rect(r.pos.x,r.pos.y,1.0,r.size.y), alpha(accent, 0.32));
        let cores = if snap.cores.is_empty() { String::new() } else { format!("{} CORES", snap.cores.len()) };
        self.section(cx, x, y, "SYSTEM MATRIX", &cores);
        let cpu = snap.cpu.map_or_else(|| "—".into(), |v| format!("{v:.1}%"));
        let memory = if snap.total > 0 { format!("{:.1}/{:.1} G", snap.used as f64/1e9, snap.total as f64/1e9) }
            else { "—".into() };
        for (dy, name, value, pct, color) in [
            (29.0, "CPU", cpu, mix(self.prior.cpu.unwrap_or_default(), snap.cpu.unwrap_or_default())/100.0, accent),
            (50.0, "RAM", memory, mix(ram(&self.prior), ram(&snap)), secondary),
        ] {
            self.label(cx, rect(x,y+dy,30.0,18.0), name, color, 0.0, true);
            self.glass.paint(cx, rect(x+34.0,y+dy+5.0,108.0,8.0), color, 3.0, pct);
            self.label(cx, rect(x+144.0,y+dy,92.0,18.0), &value, self.ink(7), 1.0, false);
        }
        self.scope(cx, rect(x,y+76.0,236.0,36.0), None);
        if !snap.cores.is_empty() {
            let width = 236.0/snap.cores.len() as f64;
            for (i, cpu) in snap.cores.iter().enumerate() {
                self.fill(cx, rect(x+i as f64*width,y+116.0,width*0.86,3.0), alpha(accent, 0.1+cpu*0.009));
            }
        }

        let stream = r.pos.y+r.size.y-105.0;
        let processes = y+126.0;
        let free = (stream-processes-77.0).max(0.0);
        let count = ((free*0.56/22.0) as usize).max(1);
        let log = processes+48.0+count as f64*22.0;
        let lines = ((stream-log-25.0)/22.0).max(1.0) as usize;
        let title = if cfg!(makepad_os) { "RELAX DOMAINS" } else { "PROCESSES" };
        self.section(cx,x,processes,title,&format!("{}",snap.processes.len()));
        let memory = if cfg!(makepad_os) { "MEM MB" } else { "RSS MB" };
        for (offset, width, name, align) in [
            (0.0,44.0,"PID",0.0), (46.0,72.0,"NAME",0.0), (120.0,18.0,"S",0.5),
            (138.0,45.0,"CPU %",1.0), (184.0,52.0,memory,1.0),
        ] {
            self.label(cx, rect(x+offset,processes+24.0,width,21.0), name, self.muted(), align, false);
        }
        self.proc_rect = rect(x,processes+45.0,236.0,22.0*count as f64);
        self.process_offset = self.process_offset.min(self.process_rows.len().saturating_sub(count));
        if self.process_rows.is_empty() {
            self.label(cx, rect(x,processes+45.0,236.0,22.0),
                if self.sample_time.is_none() { "Waiting for sample" } else { "Process data unavailable" },
                self.muted(), 0.0, false);
        }
        for i in 0..count {
            let Some(&(index, depth)) = self.process_rows.get(self.process_offset+i) else { break };
            let p = &snap.processes[index];
            let line = processes+45.0+i as f64*22.0;
            let area = rect(x,line,236.0,22.0);
            let action = DeckAction::Inspect(p.pid);
            self.handles.push(Handle { area, action });
            if self.hover == Some(action) || self.selected == Some(p.pid) {
                self.fill(cx, area, alpha(accent, 0.14));
            }
            let ink = if depth > 0 { accent } else { self.ink(7) };
            let inset = (depth.saturating_sub(1) as f64*5.0).min(35.0);
            if depth > 0 {
                self.fill(cx, rect(x-6.0,line+5.0,2.0,11.0), alpha(accent,0.84));
            }
            self.figure(cx, rect(x,line,44.0,20.0), self.muted(), 0.0, format_args!("{}", p.pid));
            self.label(cx, rect(x+46.0+inset,line,72.0-inset,20.0), &p.name, ink, 0.0, false);
            self.figure(cx, rect(x+120.0,line,18.0,20.0), self.muted(), 0.5, format_args!("{:.1}", p.state));
            self.figure(cx, rect(x+184.0,line,52.0,20.0), self.muted(), 1.0, format_args!("{:.0}", p.memory as f64/1e6));
            let cpu = rect(x+138.0,line,45.0,20.0);
            if let Some(v) = p.cpu {
                self.figure(cx, cpu, ink, 1.0, format_args!("{v:.1}"));
                let prior = if transition > 0.0 {
                    self.prior_cpu.get(&p.pid).copied().unwrap_or(0.0)
                } else { v };
                let rate = mix(prior, v).min(100.0);
                if rate > 0.0 {
                    self.glass.paint(cx, rect(x+138.0,line+17.0,45.0*rate as f64/100.0+6.0,5.0), accent, 0.0, 0.0);
                }
            } else {
                self.label(cx, cpu, "—", ink, 1.0, false);
            }
        }

        let history = &term.effects.history;
        self.section(cx,x,log,"COMMAND TIMELINE",&history.blocks.len().to_string());
        self.log_rect = rect(x,log+25.0,236.0,22.0*lines as f64);
        self.command_offset = self.command_offset.min(history.blocks.len().saturating_sub(lines));
        if history.blocks.is_empty() {
            self.label(cx, rect(x,log+25.0,236.0,22.0), "No commands submitted", self.muted(), 0.0, false);
        }
        for (i, b) in history.blocks.iter().rev().skip(self.command_offset).take(lines).enumerate() {
            let line = log+25.0+i as f64*22.0;
            let area = rect(x,line,236.0,22.0);
            let action = DeckAction::Go(b.output);
            self.handles.push(Handle { area, action });
            if self.hover == Some(action) { self.fill(cx, area, alpha(accent,0.12)); }
            let mark = b.mark();
            let color = term.mark_color(mark, 1.0);
            let badge = rect(x,line,27.0,22.0);
            match mark {
                Mark::Error => self.figure(cx, badge, color, 0.0, format_args!("E{}", b.errors.max(1))),
                Mark::Warning => self.figure(cx, badge, color, 0.0, format_args!("W{}", b.warnings)),
                Mark::Success => self.label(cx, badge, "OK", color, 0.0, false),
                Mark::Plain => self.label(cx, badge, "›", color, 0.0, false),
            }
            self.label(cx, rect(x+28.0,line,147.0,22.0), &b.text, self.ink(7), 0.0, false);
            let elapsed = rect(x+176.0,line,60.0,22.0);
            if let Some(d) = b.duration {
                self.figure(cx, elapsed, self.muted(), 1.0, format_args!("{d:.2}s"));
            } else {
                self.figure(cx, elapsed, self.muted(), 1.0, format_args!("{:.1}s…", now-b.started));
            }
        }

        let (cols, rows) = term.grid().unwrap_or_default();
        self.section(cx,x,stream,"STREAM / VT",&format!("{cols}×{rows}"));
        let rate = term.effects.meter.latest();
        let value = format!("{:.1} KB/s   {:.0} L/s   {:.0} KPM", rate.kb, rate.lines, rate.keys);
        self.label(cx, rect(x,stream+26.0,236.0,19.0), &value, self.ink(7), 0.0, false);
        self.badges(cx, term, x, stream+51.0);
        if let Some(s) = &term.session {
            for i in 0..16 {
                let action = DeckAction::Swatch(i);
                let rise = if self.hover == Some(action) { 5.0 } else { 0.0 };
                let area = rect(x+14.75*i as f64,stream+81.0-rise,13.0,11.0+rise);
                self.fill(cx, area, MpTerm::rgb_to_vec4(s.terminal.palette[i],1.0));
                self.handles.push(Handle { area, action });
            }
        }
    }

    fn overlay(&mut self, cx: &mut Cx2d, r: Rect, t: &MpTerm) {
        self.handles.clear();
        let palette = self.popup == Popup::Palette;
        let count = if palette { (((r.size.y-85.0)/26.0).max(1.0) as usize).min(self.menu.len()).min(13) } else { 0 };
        let w = (r.size.x-18.0).clamp(0.0,486.0);
        let x = r.pos.x + (r.size.x-w)*0.5;
        let h = 47.0 + 26.0*count as f64;
        let mut y = r.pos.y + if palette { (r.size.y*0.12).min(48.0) } else { 9.0 };
        let search = &t.effects.history.search;
        if !palette {
            // Use the scroll destination, so the panel stays still during the glide.
            if let (Some(hit), Some(session)) = (search.hits.get(search.current), &t.session) {
                let screen = session.terminal.screen();
                let top = screen.absolute_of_virtual(screen.scrollback.len().saturating_sub(t.effects.target as usize));
                let line = t.rect.pos.y + t.inner_padding().y + hit.row.saturating_sub(top) as f64*t.cell_h;
                if line < y+h+7.0 && r.size.y > 2.0*(h+9.0) { y = r.pos.y+r.size.y-h-9.0; }
            }
        }
        let panel = rect(x,y,w,h);
        let accent = self.accent();
        self.glass.new_draw_call(cx);
        self.draw_label.new_draw_call(cx);
        self.draw_heading.new_draw_call(cx);
        self.fill(cx, rect(x-4.0,y-3.0,w+8.0,h+10.0), vec4(0.0,0.0,0.0,0.46));
        self.fill(cx, panel, alpha(self.ink(0),0.98));
        self.glass.paint(cx, panel, alpha(accent,0.58), 2.0, 0.0);
        self.label(cx, rect(x+13.0,y+4.0,58.0,35.0), if palette { "DECK /" } else { "FIND /" }, accent, 0.0, true);
        let reserve = if palette { 112.0 } else { 235.0 };
        self.label(cx, rect(x+71.0,y+4.0,w-reserve,35.0), &format!("{}▏",self.query), self.ink(7), 0.0, false);
        self.button(cx, rect(x+w-32.0,y+10.0,23.0,22.0), "×", DeckAction::Dismiss, false);
        if palette {
            let first = (self.choice+1).saturating_sub(count);
            for i in first..first+count {
                let (name, action) = self.menu[i].clone();
                let area = rect(x+9.0,y+40.0+(i-first) as f64*26.0,w-18.0,25.0);
                self.handles.push(Handle { area, action });
                let hot = i == self.choice || self.hover == Some(action);
                if hot { self.fill(cx, area, alpha(accent, 0.17)); }
                self.label(cx, rect(area.pos.x+9.0,area.pos.y,area.size.x-18.0,25.0), &name,
                    if hot { accent } else { self.ink(7) }, 0.0, false);
            }
        } else {
            let index = if search.hits.is_empty() { 0 } else { search.current+1 };
            self.label(cx, rect(x+w-161.0,y+4.0,65.0,35.0), &format!("{index} / {}",search.hits.len()), self.muted(), 1.0, false);
            self.button(cx, rect(x+w-89.0,y+10.0,23.0,22.0), "↑", DeckAction::Next(true), false);
            self.button(cx, rect(x+w-61.0,y+10.0,23.0,22.0), "↓", DeckAction::Next(false), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_nested_splits_preserves_sibling_and_tab_focus() {
        let mut ws = Workspace::default();
        let a = ws.add(None);
        let b = ws.add(Some(Axis::Right));
        let c = ws.add(Some(Axis::Down));
        let other = ws.add(None);
        assert_eq!(ws.close(), other);
        assert_eq!(ws.active(), c);
        let mut panes = Vec::new();
        let mut handles = Vec::new();
        ws.tabs[0].tree.resize(b, 0.25);
        ws.tabs[0].tree.layout(rect(0.0,0.0,806.0,606.0), &mut panes, &mut handles);
        assert_eq!(panes[0].1.size.x, 200.0);
        assert_eq!(panes[2].1.size.y, 300.0);
        assert_eq!(handles.len(), 2);
        ws.tabs[0].active = a;
        assert_eq!(ws.close(), a);
        assert_eq!(ws.active(), b);
        assert_eq!(ws.close(), b);
        assert_eq!(ws.active(), c);
        assert_eq!(ws.close(), c);
        assert!(ws.tabs.is_empty());
    }

    #[test]
    fn deck_shortcuts_leave_control_keys_alone() {
        let mut mods = KeyModifiers { control: true, ..Default::default() };
        for code in [KeyCode::KeyC, KeyCode::KeyD, KeyCode::KeyR, KeyCode::KeyZ, KeyCode::KeyV, KeyCode::KeyF] {
            assert_eq!(shortcut(code, &mods), None);
        }
        assert_eq!(shortcut(KeyCode::Equals, &mods), Some(DeckAction::Zoom(1)));
        mods.shift = true;
        assert_eq!(shortcut(KeyCode::KeyD, &mods), Some(DeckAction::Add(Some(Axis::Right))));
        mods.control = false;
        mods.logo = true;
        assert_eq!(shortcut(KeyCode::KeyF, &mods), Some(DeckAction::Find));
    }

    #[test]
    fn standalone_and_embedded_templates_register() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::widget::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, { use mod.widgets.* CommandDeck{} });
            let deck = WidgetRef::script_from_value(vm, value);
            let value = script_eval!(vm, { use mod.widgets.* MpTerm{} });
            let embedded = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            assert!(deck.borrow::<CommandDeck>().is_some());
            assert!(!embedded.borrow::<MpTerm>().unwrap().scifi_mode);
        });
    }
}
