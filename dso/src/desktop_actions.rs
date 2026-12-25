//! What the keys of the bench and the mouse on its signals do.
use super::*;
use crate::{
    event::DigitId, desktop_mode::*, desktop_view::{CARDS, CARD_KEYS, GIZMO_KEYS, PANES},
    desktop_widgets::{DeskTableAction, DsoBenchSurface, Scene, SurfaceAction, TimePane},
    measurement_gizmos::GizmoKind,
};

/// The keys of a choice.
pub(crate) const PICKS: [LiveId; 6] = [id!(dk0), id!(dk1), id!(dk2), id!(dk3), id!(dk4), id!(dk5)];
const CHANNEL_KEYS: [LiveId; 4] = [id!(dk_ch1), id!(dk_ch2), id!(dk_ch3), id!(dk_ch4)];

/// The views of the scope's own pane, in the order of their keys.
pub(crate) const VIEWS: [RenderMode; 6] =
    [RenderMode::Trace, RenderMode::Phosphor, RenderMode::Spectrum, RenderMode::Waterfall, RenderMode::Surface, RenderMode::Phase];
/// The views that the key above another pane steps through.
const PANE_VIEWS: [RenderMode; 6] =
    [RenderMode::Spectrum, RenderMode::SpectrumScroll, RenderMode::Surface, RenderMode::Waterfall, RenderMode::Phase, RenderMode::Phosphor];

/// The channel whose X–Y view holds the bench's math trace.
pub(crate) const MATH_VIEW: Channel = Channel::Ch1;

/// How far from a line the mouse takes hold of it.
const REACH: f64 = 6.;

/// What a press on the signals moves.
#[derive(Clone)]
pub(crate) enum Held {
    /// A bar between two panes, and how far from it the press was.
    Bar(Bar, f64),
    /// One of the time cursors, on the axis of a pane.
    Time(usize, TimePane, f64),
    /// One of the voltage cursors in a pane.
    Volt(usize, Rect, f64),
    /// The picture of a plot, or a flag at its side.
    Plot(WidgetRef),
}

#[derive(Clone)]
pub(crate) struct Hold { digit: DigitId, held: Held }

/// A card that moves with the mouse or a finger, or changes its size.
#[derive(Clone, Copy)]
pub(crate) struct Carry { card: LiveId, digit: DigitId, from: Vec2d, sizes: bool }

/// Follows the contact that moves the card `id`, now at `place`, by its title or its lower right
/// corner. Gives whether it is the corner, and where that or the upper left one goes.
pub(crate) fn carried(cx: &Cx, carry: &mut Option<Carry>, card: &WidgetRef, id: LiveId, place: Rect, actions: &Actions) -> Option<(bool, Vec2d)> {
    let mut to = None;
    for (part, sizes) in [(id!(dk_grip), false), (id!(dk_size), true)] {
        let view = card.view(cx, &[part]);
        if view.is_empty() { continue; }
        if let Some(down) = view.finger_down(actions).filter(|d| d.is_primary_hit() && carry.is_none()) {
            let from = if sizes { down.abs - place.pos - place.size } else { down.abs - place.pos };
            *carry = Some(Carry { card: id, digit: down.digit_id, from, sizes });
        }
        let Some(held) = carry.filter(|c| c.card == id && c.sizes == sizes) else { continue };
        if let Some(moved) = view.finger_move(actions).filter(|moved| moved.digit_id == held.digit) { to = Some((sizes, moved.abs - held.from)); }
        if view.finger_up(actions).is_some_and(|up| up.digit_id == held.digit) { *carry = None; }
    }
    to
}

impl Scene {
    /// The bar or cursor there. A flag comes before the cursors: those can be taken anywhere else on their line.
    fn held(&self, at: Vec2d) -> Option<Held> {
        if let Some(bar) = self.bars.iter().find(|bar| bar.rect.contains(at)) {
            let off = at - bar.rect.center();
            return Some(Held::Bar(*bar, if bar.upright { off.x } else { off.y }));
        }
        if self.flags.iter().any(|flag| flag.rect.contains(at)) { return None; }
        if let (Some(times), Some(pane)) = (self.times, self.panes.iter().find(|pane| pane.rect.contains(at))) {
            // Where both lie together, the later one comes away first.
            let near = [1, 0].into_iter().filter(|&i| (pane.x(times[i]) - at.x).abs() <= REACH);
            if let Some(i) = near.min_by(|a, b| (pane.x(times[*a]) - at.x).abs().total_cmp(&(pane.x(times[*b]) - at.x).abs())) {
                return Some(Held::Time(i, *pane, at.x - pane.x(times[i])));
            }
        }
        if let Some((pane, shares, _)) = self.volts.as_ref().filter(|(pane, ..)| pane.contains(at)) {
            let y = |i: usize| pane.pos.y + pane.size.y * shares[i];
            let near = [1, 0].into_iter().filter(|&i| (y(i) - at.y).abs() <= REACH);
            if let Some(i) = near.min_by(|a, b| (y(*a) - at.y).abs().total_cmp(&(y(*b) - at.y).abs())) { return Some(Held::Volt(i, *pane, at.y - y(i))); }
        }
        None
    }

    /// Whether a press there is for the bench, and not for the view below it.
    pub(crate) fn takes(&self, at: Vec2d) -> bool { self.moved.iter().any(|pane| pane.contains(at)) || self.held(at).is_some() }
}

impl App {
    /// Handles what the bench's keys and its signals ask for.
    pub(super) fn handle_desktop(&mut self, cx: &mut Cx, actions: &Actions) {
        self.handle_sheet(cx, actions);
        self.handle_cards(cx, actions);
        let surface = self.bench.over.widget(cx, ids!(dk_surface)).widget_uid();
        let table = self.bench.over.widget(cx, ids!(dk_log)).widget_uid();
        for action in actions.iter().filter_map(|action| action.as_widget_action()) {
            if action.widget_uid == surface {
                if let Some(action) = action.action.downcast_ref::<SurfaceAction>() { self.touch_surface(cx, action); }
                continue;
            }
            if action.widget_uid == table {
                if let Some(DeskTableAction::Row(row)) = action.action.downcast_ref() {
                    let s = inst(cx);
                    // The packet comes to the middle of the time axis.
                    let time = s.desk.log.lines(s.desk.errors).nth(*row).map(|line| line.time);
                    if let Some(time) = time { let result = s.set(Control::DelaySeconds(time)); self.report(result); }
                }
                continue;
            }
            if let Some(view @ (ViewAction::FingerHoverIn(_) | ViewAction::FingerHoverOut(_) | ViewAction::FingerUp(_))) = action.action.downcast_ref::<ViewAction>() {
                let path = cx.widget_tree().path_to(action.widget_uid);
                let Some(i) = GIZMO_KEYS.iter().position(|key| path.last() == Some(key)) else { continue };
                let (s, kind) = (inst(cx), GizmoKind::ALL[i]);
                match view {
                    ViewAction::FingerHoverIn(_) => s.hover_gizmo(Some(kind)),
                    ViewAction::FingerHoverOut(_) if s.gizmos.hovered == Some(kind) => s.hover_gizmo(None),
                    ViewAction::FingerUp(up) if app_actions::is_tap(up) => s.toggle_gizmo(kind),
                    ViewAction::FingerUp(up) if !up.is_over && s.gizmos.hovered == Some(kind) => s.hover_gizmo(None),
                    _ => {}
                }
                continue;
            }
            if !matches!(action.action.downcast_ref(), Some(ButtonAction::Clicked(_))) { continue; }
            // The key's name after those of the groups it lies in.
            let path = cx.widget_tree().path_to(action.widget_uid);
            let Some((&id, groups)) = path.split_last().filter(|(_, groups)| groups.contains(&id!(desktop_shell)) || groups.contains(&id!(desktop_over))) else { continue };
            let result = self.desk_press(cx, id, groups);
            edit(cx);
            self.report(result);
        }
    }

    /// Gives the Settings sheet its own actions, as the touch layout does.
    fn handle_sheet(&mut self, cx: &mut Cx, actions: &Actions) {
        if inst(cx).focus { return; }
        let sheet: ActionsBuf = actions.iter().filter_map(|action| action.as_widget_action()).filter(|action| {
            let path = cx.widget_tree().path_to(action.widget_uid);
            // The USB keys were handled before the bench got the actions.
            path.contains(&id!(settings_modal)) && !path.last().is_some_and(|id| matches!(*id, id!(usb_link_toggle) | id!(usb_link_debug)))
        }).map(|action| Box::new(action.clone()) as Action).collect();
        if sheet.is_empty() { return; }
        inst(cx).desk.on = false;
        self.handle_actions(cx, &sheet);
        inst(cx).desk.on = true;
    }

    fn desk_press(&mut self, cx: &mut Cx, id: LiveId, groups: &[LiveId]) -> Result<(), String> {
        let pool = cx.task_pool();
        let s = inst(cx);
        let card = CardKind::ALL.into_iter().find(|kind| groups.contains(&CARDS[*kind as usize]));
        if let Some(i) = PICKS.iter().position(|pick| *pick == id) {
            if groups.contains(&id!(dk_space)) { s.set_space(Space::ALL[i]); } else { s.set_desk_view(Preset::Wave(VIEWS[i])); }
            return Ok(());
        }
        if let Some(i) = CHANNEL_KEYS.iter().position(|key| *key == id) {
            let control = s.channel_key_control(CHANNELS[i])?;
            return s.set(control);
        }
        if let Some(kind) = CardKind::ALL.into_iter().find(|kind| CARD_KEYS[*kind as usize] == id) { s.toggle_card(kind); return Ok(()); }
        match (id, card) {
            (id!(dk_la), _) => {
                let on = s.logic_enabled().ok_or("Waiting for the logic analyzer readback")?;
                s.set(Control::LogicEnabled(!on))?;
                // The lanes lie below the traces in this workspace.
                if !on { s.set_space(Space::Mixed); }
            }
            (id!(dk_math), _) => s.set_math(MATH_VIEW, |math| math.enabled = !math.enabled),
            (id!(dk_usb), _) => s.usb_channel(!s.usb_gadget.open),
            (id!(dk_less) | id!(dk_more), _) => return s.adjust(Adjustment::TimeScale, if id == id!(dk_more) { 1 } else { -1 }),
            (id!(dk_run), _) => return s.toggle_run(),
            (id!(dk_theme), _) => return s.set_theme(cycle(&display_appearance::Theme::ALL, s.theme)).map_err(|e| format!("Saving theme: {e}")),
            (id!(dk_settings), _) => s.set_focus(!s.focus),
            (id!(dk_times), _) => s.toggle_times(),
            (id!(dk_volts), _) => s.toggle_volts(),
            (id!(dk_gizmos), _) => {
                s.toggle_gizmos();
                if s.gizmos.enabled && !s.desk.card(CardKind::Measure).open { s.toggle_card(CardKind::Measure); }
            }
            (id!(dk_close), Some(kind)) => s.toggle_card(kind),
            (_, Some(CardKind::Ascii)) => serial_ascii_widget::press(cx, id),
            (id!(dk_errors), _) => s.desk.errors = !s.desk.errors,
            (id!(dk_clear), _) => s.desk.log.clear(),
            (id!(dk_detect), _) => s.desk.search = Search::Wanted,
            (id!(dk_next), Some(_)) => {
                let spec = s.bus.next_display().ok_or("This protocol drives no display")?;
                return s.bus.apply_display(&pool, spec);
            }
            (id!(dk_next), None) => {
                let pane = PANES.iter().position(|pane| groups.contains(pane)).and_then(|i| self.bench.plan.panes.get(i));
                if let Some(&(_, Show::View(mode, slot))) = pane { *s.desk.view_mut(slot) = cycle(&PANE_VIEWS, mode); }
            }
            _ => {}
        }
        Ok(())
    }

    /// Moves a card by its title, and the lower right corner of those that have one.
    fn handle_cards(&mut self, cx: &mut Cx, actions: &Actions) {
        for card in CardKind::ALL {
            let (place, id) = (self.card_place(cx, card), CARDS[card as usize]);
            let view = self.bench.over.widget(cx, &[id]);
            let Some((sizes, to)) = carried(cx, &mut self.bench.carry, &view, id, place, actions) else { continue };
            if sizes { self.resize_card(cx, card, to); }
            else {
                let room = self.card_room();
                inst(cx).desk.card_mut(card).move_to(room, to);
            }
            self.place_cards(cx);
        }
        let result = serial_ascii_widget::tap_line(cx, &self.bench.over.widget(cx, ids!(dk_ascii)), actions);
        self.report(result);
    }

    /// The mouse on the signals: it moves bars, cursors, flags and the picture.
    fn touch_surface(&mut self, cx: &mut Cx, action: &SurfaceAction) {
        match *action {
            SurfaceAction::None => {}
            SurfaceAction::Down { at, digit } => {
                if self.bench.hold.is_some() { return; }
                let mut held = self.hit(cx, at);
                if let Some(Held::Plot(plot)) = &held {
                    if !plot.borrow_mut::<plot::DsoPlot>().is_some_and(|mut plot| plot.bench_press(cx, at, digit)) { held = None; }
                }
                self.bench.hold = held.map(|held| Hold { digit, held });
            }
            SurfaceAction::Move { at, digit } => {
                let Some(hold) = self.bench.hold.clone().filter(|hold| hold.digit == digit) else { return };
                let s = inst(cx);
                match hold.held {
                    Held::Bar(bar, off) => { s.desk.drag_bar(bar, if bar.upright { at.x } else { at.y } - off); s.dirty = true; }
                    Held::Time(i, pane, off) => {
                        let x = (at.x - off).clamp(pane.rect.pos.x, pane.rect.pos.x + pane.rect.size.x);
                        if let Some(times) = &mut s.desk.times.at { times[i] = pane.time(x); }
                    }
                    Held::Volt(i, pane, off) => {
                        if let Some(shares) = &mut s.desk.volts.at { shares[i] = ((at.y - off - pane.pos.y) / pane.size.y).clamp(0., 1.); }
                    }
                    Held::Plot(plot) => if let Some(mut plot) = plot.borrow_mut::<plot::DsoPlot>() { plot.bench_move(cx, at, digit); },
                }
                self.show_surface(cx);
            }
            SurfaceAction::Up { at, digit, cancelled } => {
                let Some(hold) = self.bench.hold.take_if(|hold| hold.digit == digit) else { return };
                if let Held::Plot(plot) = hold.held {
                    if let Some(mut plot) = plot.borrow_mut::<plot::DsoPlot>() { plot.bench_release(cx, at, digit, cancelled); };
                }
                self.show_surface(cx);
            }
            SurfaceAction::Over { at } => {
                let cursor = match self.hit(cx, at) {
                    Some(Held::Bar(bar, _)) => if bar.upright { MouseCursor::ColResize } else { MouseCursor::RowResize },
                    Some(Held::Time(..)) => MouseCursor::EwResize,
                    Some(Held::Volt(..)) => MouseCursor::NsResize,
                    Some(Held::Plot(plot)) => plot.borrow::<plot::DsoPlot>().and_then(|p| p.gizmo_cursor(at, false))
                        .unwrap_or_else(|| if self.surface_scene(cx).flags.iter().any(|flag| flag.rect.contains(at)) { MouseCursor::Grab } else { MouseCursor::Default }),
                    _ => MouseCursor::Default,
                };
                cx.set_cursor(cursor);
            }
            SurfaceAction::Scroll { at, delta, upright } => {
                let scene = self.surface_scene(cx);
                if !scene.panes.iter().any(|pane| pane.rect.contains(at)) { return; }
                let sum = self.bench.wheel + delta;
                let steps = sum.trunc();
                self.bench.wheel = sum - steps;
                if steps == 0. { return; }
                let steps = steps.clamp(-6., 6.) as i32;
                let s = inst(cx);
                // A channel's own pane scales that channel.
                let ch = self.bench.plan.panes.iter().find(|(rect, _)| rect.contains(at)).and_then(|(_, show)| if let Show::Channel(ch) = show { Some(*ch) } else { None })
                    .unwrap_or_else(|| s.selected_channel());
                let result = if upright { s.adjust_channel(ch, Adjustment::VerticalScale, steps) } else { s.adjust(Adjustment::TimeScale, steps) };
                self.report(result);
            }
        }
    }

    /// What a press there moves.
    fn hit(&self, cx: &mut Cx, at: Vec2d) -> Option<Held> {
        let scene = self.surface_scene(cx);
        let held = scene.held(at);
        if matches!(held, Some(Held::Bar(..))) { return held; }
        let mut plots = self.panes_with_time(cx);
        if self.bench.plan.scene.is_some() && self.pane_accepts_input(cx, at) { plots.push(self.panel.widget(cx, ids!(plot))); }
        let s = cx.get_global_ref::<Instrument>()?;
        let plot = plots.into_iter().find(|plot| plot.borrow::<plot::DsoPlot>().is_some_and(|p| p.flat_panes(s).any(|(rect, ..)| rect.contains(at))));
        if plot.as_ref().is_some_and(|w| w.borrow::<plot::DsoPlot>().is_some_and(|p| p.gizmo_cursor(at, true).is_some())) {
            return plot.map(Held::Plot);
        }
        held.or_else(|| plot.map(Held::Plot))
    }

    /// Draws the cursors, flags and bars where they are now.
    pub(crate) fn show_surface(&self, cx: &mut Cx) {
        let scene = self.surface_scene(cx);
        if let Some(mut surface) = self.bench.over.widget(cx, ids!(dk_surface)).borrow_mut::<DsoBenchSurface>() { surface.show(cx, scene); };
    }
}

impl Instrument {
    /// Keeps the selected channel's waveform in the first free reference, or clears both when they are in use.
    pub(crate) fn next_reference(&mut self) -> Result<(), String> {
        let Some(slot) = [0, 1].into_iter().find(|&slot| self.raw.refs.slots[slot].is_none()) else {
            for slot in 0..2 { self.raw.refs.slots[slot] = None; }
            self.desk.refs = [false; 2];
            return Ok(());
        };
        let frame = self.acquired_record()[self.selected_channel().index()].clone();
        let record = frame.as_deref().and_then(raw_record::Record::capture).ok_or("Waiting for time-aligned samples of this channel")?;
        self.raw.refs.slots[slot] = Some(record);
        self.raw.refs.appearance[slot] = Default::default();
        self.desk.refs[slot] = true;
        Ok(())
    }
}
