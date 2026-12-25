//! What the keys of the bench do. Rows, steppers and choices repeat the same inner names, so a
//! click is told apart by the group it lies in.
use super::*;
use crate::{
    bus_decode::Protocol, bus_panel::{self, Input}, conditioning::{stepped, Filter as Prefilter}, desktop_mode::{*, Tab}, desktop_view, generator_panel::generator_step,
    input_options::{Bandwidth, ProbeKind, ProbeType}, plot::MATH_OPS, trigger_family::{Family, Setting},
};

/// The keys of a choice.
pub(crate) const PICKS: [LiveId; 23] = [
    id!(dk0), id!(dk1), id!(dk2), id!(dk3), id!(dk4), id!(dk5), id!(dk6), id!(dk7), id!(dk8), id!(dk9), id!(dk10), id!(dk11),
    id!(dk12), id!(dk13), id!(dk14), id!(dk15), id!(dk16), id!(dk17), id!(dk18), id!(dk19), id!(dk20), id!(dk21), id!(dk22),
];
const CHOICES: [LiveId; 40] = [
    id!(dk_space), id!(dk_transport), id!(dk_view), id!(dk_cursor_axis), id!(dk_tabs), id!(dk_dock_tabs), id!(dk_filter), id!(dk_bits_low),
    id!(dk_bits_high), id!(dk_channel), id!(dk_coupling), id!(dk_probe), id!(dk_bandwidth), id!(dk_prefilter), id!(dk_prefilter_more),
    id!(dk_math_op), id!(dk_math_more), id!(dk_math_a), id!(dk_math_b), id!(dk_sweep), id!(dk_source), id!(dk_family0), id!(dk_family1),
    id!(dk_family2), id!(dk_slope), id!(dk_path), id!(dk_noise), id!(dk_protocol), id!(dk_lines), id!(dk_wave), id!(dk_wave_more),
    id!(dk_gen_out), id!(dk_fra_a), id!(dk_fra_b), id!(dk_replay_source), id!(dk_replay_slot), id!(dk_ui_mode), id!(dk_hdmi), id!(dk_lcd), id!(dk_acquire),
];
const STEPPERS: [LiveId; 27] = [
    id!(dk_time), id!(dk_delay), id!(dk_cursor_a), id!(dk_cursor_b), id!(dk_ch1), id!(dk_ch2), id!(dk_ch3), id!(dk_ch4), id!(dk_vdiv), id!(dk_offset),
    id!(dk_corner), id!(dk_corner2), id!(dk_math_delay), id!(dk_level), id!(dk_holdoff), id!(dk_position), id!(dk_threshold),
    id!(dk_pin0), id!(dk_pin1), id!(dk_pin2), id!(dk_pin3), id!(dk_pin4), id!(dk_pin5), id!(dk_gen_hz), id!(dk_gen_vpp), id!(dk_gen_offset), id!(dk_gen_shape),
];
pub(crate) const CHANNEL_ROWS: [LiveId; 4] = [id!(dk_ch1), id!(dk_ch2), id!(dk_ch3), id!(dk_ch4)];
pub(crate) const PIN_ROWS: [LiveId; 6] = [id!(dk_pin0), id!(dk_pin1), id!(dk_pin2), id!(dk_pin3), id!(dk_pin4), id!(dk_pin5)];
pub(crate) const PARAMS: [LiveId; 6] = [id!(dk_param0), id!(dk_param1), id!(dk_param2), id!(dk_param3), id!(dk_param4), id!(dk_param5)];
pub(crate) const BUS_ROWS: [(LiveId, Protocol); 3] = [(id!(dk_i2c), Protocol::I2c), (id!(dk_spi), Protocol::Spi), (id!(dk_uart), Protocol::Uart)];
pub(crate) const REF_ROWS: [LiveId; 2] = [id!(dk_ref_a), id!(dk_ref_b)];
pub(crate) const VIEW_ROWS: [LiveId; 10] = [id!(dk_set0), id!(dk_set1), id!(dk_set2), id!(dk_set3), id!(dk_set4), id!(dk_set5), id!(dk_set6), id!(dk_set7), id!(dk_set8), id!(dk_set9)];
pub(crate) const THEMES: [LiveId; 10] = [id!(dk_theme0), id!(dk_theme1), id!(dk_theme2), id!(dk_theme3), id!(dk_theme4), id!(dk_theme5), id!(dk_theme6), id!(dk_theme7), id!(dk_theme8), id!(dk_theme9)];
pub(crate) const CONTROLLERS: [LiveId; 4] = [id!(dk_ctl0), id!(dk_ctl1), id!(dk_ctl2), id!(dk_ctl3)];
const ROWS: [LiveId; 28] = [
    id!(dk_ch1), id!(dk_ch2), id!(dk_ch3), id!(dk_ch4), id!(dk_math), id!(dk_logic), id!(dk_i2c), id!(dk_spi), id!(dk_uart), id!(dk_other_bus),
    id!(dk_usb), id!(dk_afg), id!(dk_ref_a), id!(dk_ref_b), id!(dk_set0), id!(dk_set1), id!(dk_set2), id!(dk_set3), id!(dk_set4), id!(dk_set5),
    id!(dk_set6), id!(dk_set7), id!(dk_set8), id!(dk_set9), id!(dk_ctl0), id!(dk_ctl1), id!(dk_ctl2), id!(dk_ctl3),
];

#[cfg(test)]
pub(crate) fn groups() -> impl Iterator<Item = LiveId> { CHOICES.into_iter().chain(STEPPERS).chain(ROWS).chain(desktop_view::SECTIONS).chain(THEMES).chain(PARAMS) }

/// The views above the signals, in the order of their keys.
pub(crate) const VIEWS: [RenderMode; 6] =
    [RenderMode::Trace, RenderMode::Phosphor, RenderMode::Spectrum, RenderMode::Waterfall, RenderMode::Surface, RenderMode::Phase];
pub(crate) const COUPLINGS: [Coupling; 3] = [Coupling::DC, Coupling::AC, Coupling::Ground];
pub(crate) const PROBES: [(ProbeKind, f64); 4] = [(ProbeKind::Voltage, 1.), (ProbeKind::Voltage, 10.), (ProbeKind::Voltage, 100.), (ProbeKind::Current, 0.1)];
pub(crate) const BANDWIDTHS: [Bandwidth; 2] = [Bandwidth::Full, Bandwidth::Megahertz(20)];
pub(crate) const PREFILTERS: [Prefilter; 4] = [Prefilter::Off, Prefilter::LowPass, Prefilter::HighPass, Prefilter::BandPass];
pub(crate) const PREFILTERS_MORE: [Prefilter; 4] = [Prefilter::Notch50, Prefilter::Notch60, Prefilter::Boxcar, Prefilter::Median];
pub(crate) const SWEEPS: [TriggerSweep; 4] = [TriggerSweep::Auto, TriggerSweep::Normal, TriggerSweep::Single, TriggerSweep::FreeRun];
pub(crate) const SLOPES: [TriggerSlope; 3] = [TriggerSlope::Rising, TriggerSlope::Falling, TriggerSlope::Either];
pub(crate) const HDMI: [display_appearance::HdmiOutputMode; 3] = [display_appearance::HdmiOutputMode::Off,
    display_appearance::HdmiOutputMode::Scope1080p, display_appearance::HdmiOutputMode::MakepadOsDesktop];
pub(crate) const LCD: [display_appearance::PanelPower; 2] = [display_appearance::PanelPower::On, display_appearance::PanelPower::Off];

/// The channel whose X–Y view holds the bench's math trace.
pub(crate) const MATH_VIEW: Channel = Channel::Ch1;

/// The bench script behind the Run key. It measures the simulated loopback, never the scope.
pub(crate) const SCRIPT: &str = "use mod.bench
bench.channel(1, 0.5)
bench.sine(1000, 2)
bench.output(true)
bench.time_div(0.0005)
bench.capture(4)
bench.assert_in_range(\"frequency\", bench.freq(1), 990, 1010, \"Hz\")
bench.assert_below(\"distortion\", bench.thd_db(1), -40, \"dB\")";

impl App {
    /// Handles what the bench's keys ask for.
    pub(super) fn handle_desktop(&mut self, cx: &mut Cx, actions: &Actions) {
        self.handle_canvas(cx, actions);
        for action in actions.iter().filter_map(|action| action.as_widget_action()) {
            if !matches!(action.action.downcast_ref(), Some(ButtonAction::Clicked(_))) { continue; }
            // The key's name after those of the groups it lies in.
            let path = cx.widget_tree().path_to(action.widget_uid);
            let Some((&id, groups)) = path.split_last().filter(|(_, groups)| groups.contains(&id!(desktop_shell))) else { continue };
            let within = |known: &[LiveId]| groups.iter().rev().copied().find(|group| known.contains(group));
            let result = if let Some(index) = PICKS.iter().position(|pick| *pick == id) {
                within(&CHOICES).map_or(Ok(()), |group| self.desk_pick(cx, group, index))
            } else if id == id!(dk_less) || id == id!(dk_more) {
                within(&STEPPERS).map_or(Ok(()), |group| self.desk_step(cx, group, id == id!(dk_more)))
            } else if id == id!(dk_fold) {
                if let Some(section) = within(&desktop_view::SECTIONS) { edit(cx).desk.folded ^= 1 << desktop_view::section(section); }
                Ok(())
            } else if matches!(id, id!(dk_on) | id!(dk_open) | id!(dk_in) | id!(dk_save)) {
                within(&ROWS).map_or(Ok(()), |group| self.desk_row(cx, group, id))
            } else {
                self.desk_press(cx, id)
            };
            let s = edit(cx);
            match &result {
                Ok(()) => s.desk.notice.clear(),
                Err(error) => s.desk.notice.clone_from(error),
            }
            self.report(result);
        }
    }

    /// The mouse on the signals: it drags the picture, the trigger level or a cursor.
    fn handle_canvas(&mut self, cx: &mut Cx, actions: &Actions) {
        let panel = self.panel.view(cx, ids!(scope_panel));
        let (down, moved, up) = (panel.finger_down(actions), panel.finger_move(actions), panel.finger_up(actions));
        if down.is_none() && moved.is_none() && up.is_none() { return; }
        let widget = self.panel.widget(cx, ids!(plot));
        let Some(mut plot) = widget.borrow_mut::<plot::DsoPlot>() else { return };
        if let Some(down) = down.filter(|d| d.is_primary_hit()) {
            if self.pane_accepts_input(cx, down.abs) { plot.bench_press(cx, down.abs, down.digit_id); }
        }
        if let Some(moved) = moved { plot.bench_move(cx, moved.abs, moved.digit_id); }
        if let Some(up) = up { plot.bench_release(cx, up.abs, up.digit_id, up.cancelled); }
    }

    /// A key of a choice.
    fn desk_pick(&mut self, cx: &mut Cx, group: LiveId, i: usize) -> Result<(), String> {
        let pool = cx.task_pool();
        let s = inst(cx);
        let ch = s.selected_channel();
        let channel = CHANNELS.get(i).copied();
        match group {
            id!(dk_space) => s.set_space(Space::ALL[i]),
            id!(dk_tabs) => s.set_desk_tab(Tab::ALL[i]),
            id!(dk_dock_tabs) => s.open_dock(DockTab::ALL[i]),
            id!(dk_filter) => s.desk.filter = Filter::ALL[i],
            id!(dk_view) => s.set_desk_view(Preset::Wave(VIEWS[i])),
            id!(dk_transport) => return s.set([Control::Running(true), Control::Running(false), Control::Single, Control::ForceTrigger][i]),
            id!(dk_cursor_axis) => {
                let wanted = ["time", "voltage"][i];
                while s.cursors.mode_name() != wanted { if !s.cycle_cursors() { return Err("Choose a waveform view for cursors".into()); } }
            }
            id!(dk_channel) => s.open_input(CHANNELS[i]),
            id!(dk_bits_low) | id!(dk_bits_high) => {
                let line = i + if group == id!(dk_bits_high) { 8 } else { 0 };
                let lines = s.capture.as_ref().ok_or("No scope connection")?.logic().lines;
                return s.set(Control::LogicLine(line as u8, lines & 1 << line == 0));
            }
            id!(dk_coupling) => return s.set(Control::ChannelCoupling(ch, COUPLINGS[i])),
            id!(dk_probe) => return ProbeType::new(PROBES[i].0, PROBES[i].1).map_or(Ok(()), |probe| s.set_probe(ch, probe)),
            id!(dk_bandwidth) => return s.set(Control::Bandwidth(ch, BANDWIDTHS[i])),
            id!(dk_prefilter) | id!(dk_prefilter_more) => {
                let filter = if group == id!(dk_prefilter) { PREFILTERS } else { PREFILTERS_MORE }[i];
                if Prefilter::of(s.prefilter(ch).kind) != filter { s.set_prefilter(ch, filter.config(s.filter_rate(ch))); }
            }
            id!(dk_math_op) | id!(dk_math_more) => {
                let op = MATH_OPS[i + if group == id!(dk_math_more) { 4 } else { 0 }];
                s.set_math(MATH_VIEW, |math| (math.op, math.enabled) = (op, true));
            }
            id!(dk_math_a) | id!(dk_math_b) => {
                let [a, b] = s.phase_inputs[MATH_VIEW.index()];
                // Choosing the other input's channel swaps the two.
                let pair = if group == id!(dk_math_a) { [CHANNELS[i], if b == CHANNELS[i] { a } else { b }] }
                    else { [if a == CHANNELS[i] { b } else { a }, CHANNELS[i]] };
                s.set_phase_inputs(MATH_VIEW, pair);
            }
            id!(dk_sweep) => return s.set(if SWEEPS[i] == TriggerSweep::Single { Control::Single } else { Control::TriggerSweep(SWEEPS[i]) }),
            id!(dk_source) => return s.set(Control::TriggerSource(CHANNELS[i])),
            id!(dk_family0) | id!(dk_family1) | id!(dk_family2) => {
                let row = [id!(dk_family0), id!(dk_family1), id!(dk_family2)].iter().position(|g| *g == group).unwrap_or(0);
                return s.set(Control::TriggerSetting(Setting::Family(trigger_panel::FAMILIES[row * 4 + i].1)));
            }
            id!(dk_slope) => return s.set(Control::TriggerSlope(SLOPES[i])),
            id!(dk_path) => {
                let family = s.snapshot.as_ref().and_then(|s| s.setup.trigger_family.family);
                if family != Some(Family::Edge) { return Err("Only the Edge trigger has its own coupling".into()); }
                return s.set(Control::TriggerSetting(Setting::Coupling(trigger_panel::COUPLINGS[i].1)));
            }
            id!(dk_noise) => return s.set(Control::TriggerSetting(Setting::Noise(i == 1))),
            id!(dk_protocol) => s.choose_bus(Protocol::ALL[i]),
            id!(dk_lines) => {
                let kind = if i == 0 { Input::Pod } else { Input::Scope };
                let mut c = s.bus.config;
                let pins: Vec<usize> = (0..c.protocol.spec().pins.len()).filter(|&pin| c.pins[pin].assigned() && Input::of(c.pins[pin]) != kind).collect();
                for pin in pins {
                    c.pins[pin] = bus_panel::next_input(&c, pin, kind, s.bus.level(), true).ok_or("This protocol needs more inputs than there are channels")?;
                }
                s.bus.configure(c);
            }
            id!(dk_wave) | id!(dk_wave_more) => {
                let wave = i + if group == id!(dk_wave_more) { 4 } else { 0 };
                let change = generator_step(s, generator_panel::WAVE_BUTTONS[wave].0);
                return change.map_or(Ok(()), |change| s.set(change));
            }
            id!(dk_gen_out) => return s.set_generator_output(i == 1),
            id!(dk_fra_a) | id!(dk_fra_b) => {
                let mut pair = s.fra.inputs;
                pair[usize::from(group == id!(dk_fra_b))] = CHANNELS[i];
                return s.fra.inputs(pair);
            }
            id!(dk_replay_source) => {
                if let Some(ch) = channel { s.replay_click(&pool, [id!(replay_ch1), id!(replay_ch2), id!(replay_ch3), id!(replay_ch4)][ch.index()]); }
            }
            id!(dk_replay_slot) => return s.replay.select_slot(i),
            id!(dk_ui_mode) => return s.set_ui_mode(UiMode::ALL[i]).map_err(|e| format!("Saving UI mode: {e}")),
            id!(dk_hdmi) => return s.change_display(|d| d.set_output(HDMI[i])),
            id!(dk_lcd) => return s.change_display(|d| d.set_panel(LCD[i])),
            _ => {}
        }
        Ok(())
    }

    fn desk_step(&mut self, cx: &mut Cx, group: LiveId, up: bool) -> Result<(), String> {
        let s = inst(cx);
        let ch = s.selected_channel();
        let by = if up { 1 } else { -1 };
        if let Some(i) = CHANNEL_ROWS.iter().position(|row| *row == group) { return s.adjust_channel(CHANNELS[i], Adjustment::VerticalScale, by); }
        if let Some(pin) = PIN_ROWS.iter().position(|row| *row == group) {
            let mut c = s.bus.config;
            let kind = match Input::of(c.pins[pin]) { Input::Off => Input::Pod, kind => kind };
            c.pins[pin] = bus_panel::next_input(&c, pin, kind, s.bus.level(), up).ok_or("Every input of this kind is in use")?;
            s.bus.configure(c);
            return Ok(());
        }
        match group {
            id!(dk_time) => s.adjust(Adjustment::TimeScale, by),
            id!(dk_delay) | id!(dk_position) => s.adjust(Adjustment::Delay, by),
            id!(dk_cursor_a) | id!(dk_cursor_b) => { s.adjust_cursor(usize::from(group == id!(dk_cursor_b)), by); Ok(()) }
            id!(dk_vdiv) => s.adjust_channel(ch, Adjustment::VerticalScale, by),
            id!(dk_offset) => s.adjust_channel(ch, Adjustment::Offset, by),
            id!(dk_corner) | id!(dk_corner2) => { s.set_prefilter(ch, stepped(s.prefilter(ch), group == id!(dk_corner2), up)); Ok(()) }
            id!(dk_math_delay) => s.step_math_delay(MATH_VIEW, f64::from(by)),
            id!(dk_level) => s.adjust(Adjustment::Trigger, by),
            id!(dk_holdoff) => {
                let now = s.snapshot.as_ref().and_then(|s| s.setup.trigger_path.holdoff).ok_or("Waiting for the holdoff readback")?;
                let next = if up { if now < 1e-7 { 1e-7 } else { step_125(now, true).min(10.) } } else if now <= 1e-7 { 0. } else { step_125(now, false) };
                s.set(Control::TriggerSetting(Setting::Holdoff(next)))
            }
            id!(dk_threshold) => s.step_threshold(up),
            _ => {
                let id = match (group, up) {
                    (id!(dk_gen_hz), false) => id!(gen_f_less), (id!(dk_gen_hz), true) => id!(gen_f_more),
                    (id!(dk_gen_vpp), false) => id!(gen_a_less), (id!(dk_gen_vpp), true) => id!(gen_a_more),
                    (id!(dk_gen_offset), false) => id!(gen_o_less), (id!(dk_gen_offset), true) => id!(gen_o_more),
                    (_, false) => id!(gen_shape_less), (_, true) => id!(gen_shape_more),
                };
                generator_step(s, id).map_or_else(|| Err("Waiting for the generator readback".into()), |change| s.set(change))
            }
        }
    }

    /// The switch (`dk_on`), the row itself (`dk_open`) or its second key.
    fn desk_row(&mut self, cx: &mut Cx, group: LiveId, id: LiveId) -> Result<(), String> {
        let pool = cx.task_pool();
        let s = inst(cx);
        let switch = id == id!(dk_on);
        if let Some(i) = CHANNEL_ROWS.iter().position(|row| *row == group) {
            if switch { return s.set(Control::ToggleChannel(CHANNELS[i])); }
            s.open_input(CHANNELS[i]);
        } else if let Some(i) = REF_ROWS.iter().position(|row| *row == group) {
            if switch {
                if s.raw.refs.slots[i].is_none() { return Err("Save a waveform to this reference first".into()); }
                s.desk.refs[i] = !s.desk.refs[i];
            } else { return s.save_reference(i); }
        } else if let Some(i) = VIEW_ROWS.iter().position(|row| *row == group) {
            let (ch, view) = (s.selected_channel(), Preset::ALL[i]);
            if id == id!(dk_open) { s.set_desk_view(view); }
            else { self.edit_swipe_set(cx, ch, |set| set.toggle(view)); }
        } else if let Some(i) = CONTROLLERS.iter().position(|row| *row == group) {
            let spec = desktop_view::controllers(&s.bus).get(i).map(|c| c.0).ok_or("No controller here")?;
            return s.bus.apply_display(&pool, spec);
        } else {
            let bus = choice_of(&BUS_ROWS, group).or((group == id!(dk_other_bus)).then_some(s.bus.config.protocol));
            match (group, bus) {
                (_, Some(bus)) => {
                    let on = s.desk.bus && s.bus.config.protocol == bus;
                    s.choose_bus(bus);
                    if switch { s.desk.bus = !on; } else { s.set_desk_tab(Tab::Decode); }
                }
                (id!(dk_math), _) if switch => s.set_math(MATH_VIEW, |math| math.enabled = !math.enabled),
                (id!(dk_math), _) => {
                    s.set_desk_tab(Tab::Input);
                    s.desk.folded &= !(1 << desktop_view::section(id!(dk_sec_math)));
                }
                (id!(dk_logic), _) if switch => {
                    let on = s.logic_enabled().ok_or("Waiting for the logic analyzer readback")?;
                    return s.set(Control::LogicEnabled(!on));
                }
                (id!(dk_logic), _) => s.set_desk_tab(Tab::Decode),
                (id!(dk_usb), _) if switch => s.usb_channel(!s.usb_gadget.open),
                (id!(dk_afg), _) if switch => {
                    let on = s.generator_settings().ok_or("Waiting for the generator readback")?.on;
                    return s.set_generator_output(!on);
                }
                (id!(dk_afg), _) => s.set_desk_tab(Tab::Bench),
                _ => {}
            }
        }
        Ok(())
    }

    fn desk_press(&mut self, cx: &mut Cx, id: LiveId) -> Result<(), String> {
        let pool = cx.task_pool();
        let s = inst(cx);
        let ch = s.selected_channel();
        if let Some(i) = THEMES.iter().position(|key| *key == id) { return s.set_theme(display_appearance::Theme::ALL[i]).map_err(|e| format!("Saving theme: {e}")); }
        if let Some(i) = PARAMS.iter().position(|key| *key == id) {
            let mut c = s.bus.config;
            if let Some(param) = c.protocol.spec().params.get(i) { c.params[i] = param.next(c.params[i]); }
            s.bus.configure(c);
            return Ok(());
        }
        match id {
            id!(dk_theme_next) => return s.set_theme(cycle(&display_appearance::Theme::ALL, s.theme)).map_err(|e| format!("Saving theme: {e}")),
            id!(dk_touch_layout) => return s.set_ui_mode(UiMode::Touch).map_err(|e| format!("Saving UI mode: {e}")),
            id!(dk_remote) => {
                s.set_desk_tab(Tab::System);
                s.desk.folded &= !(1 << desktop_view::section(id!(dk_sec_remote)));
            }
            id!(dk_png) => s.request_screenshot(),
            id!(dk_show_rail) => return s.desk_key(KeyCode::KeyL).map(drop),
            id!(dk_show_dock) => return s.desk_key(KeyCode::KeyB).map(drop),
            id!(dk_show_inspector) => return s.desk_key(KeyCode::KeyI).map(drop),
            id!(dk_dock_close) => s.desk.dock = false,
            id!(dk_maximize) => s.desk.maximized = !s.desk.maximized,
            id!(dk_delay_zero) | id!(dk_position_zero) => return s.set(Control::DelaySeconds(0.)),
            id!(dk_autoset) => return s.set(Control::Autoset),
            id!(dk_cursors) => return s.toggle_desk_cursors(),
            id!(dk_measure) => s.desk.ribbon = !s.desk.ribbon,
            id!(dk_enabled) => return s.set(Control::ToggleChannel(ch)),
            id!(dk_offset_zero) => return s.set(Control::ChannelOffset(ch, 0.)),
            id!(dk_math_zero) => s.set_math(MATH_VIEW, |math| math.delay_b_s = 0.),
            id!(dk_level_mid) => return s.adjust(Adjustment::Trigger, 0),
            id!(dk_holdoff_off) => return s.set(Control::TriggerSetting(Setting::Holdoff(0.))),
            id!(dk_detect) | id!(dk_ctl_detect) => { s.desk.bus = true; return bus_panel::detect_displays(cx); }
            id!(dk_apply) => {
                let spec = s.bus.displays.first().map(|d| d.spec).ok_or("Auto-Detect names the display first")?;
                s.open_dock(DockTab::Display);
                return s.bus.apply_display(&pool, spec);
            }
            id!(dk_ctl_next) => {
                let spec = s.bus.next_display().ok_or("This protocol drives no display")?;
                return s.bus.apply_display(&pool, spec);
            }
            id!(dk_open_display) => s.open_dock(DockTab::Display),
            id!(dk_log_clear) => s.desk.log.clear(),
            id!(dk_stats_reset) => for statistics in &mut s.statistics { statistics.clear(); },
            id!(dk_gen_zero) => {
                let on = s.generator_settings().ok_or("Waiting for the generator readback")?.on;
                return s.set(Control::Generator(generator::Change::Offset(0.), on));
            }
            id!(dk_fra_capture) => return s.capture_tone(&pool),
            id!(dk_fra_save) => return s.fra.export(&pool),
            id!(dk_fra_clear) => return s.fra.clear(),
            id!(dk_replay_yes) | id!(dk_replay_no) => s.replay_answer(&pool, id == id!(dk_replay_yes)),
            id!(dk_replay_capture) | id!(dk_replay_save) | id!(dk_replay_load) | id!(dk_replay_prepare) | id!(dk_replay_arm) | id!(dk_replay_stop) => {
                // The electrical drive lives as long as its controls are open.
                s.replay.open = true;
                s.replay_click(&pool, match id {
                    id!(dk_replay_capture) => id!(replay_capture), id!(dk_replay_save) => id!(replay_save), id!(dk_replay_load) => id!(replay_load),
                    id!(dk_replay_prepare) => id!(replay_prepare), id!(dk_replay_arm) => id!(replay_arm), _ => id!(replay_stop),
                });
            }
            id!(dk_script_run) => {
                if let Some(run) = splash_api::BenchRun::current(cx).filter(|run| run.running()) { run.cancel(); return Ok(()); }
                inst(cx).desk.bench_cleared = false;
                return cx.with_vm(|vm| splash_api::bench_run(vm, script_bench::BenchScript::Source(SCRIPT.into()), "loopback"));
            }
            id!(dk_script_clear) => s.desk.bench_cleared = true,
            id!(dk_sync) => s.set_screen_sync(!s.screen_sync_enabled),
            id!(dk_numbers) => { let on = !s.overlays_visible; return s.set_overlays_visible(on).map_err(|e| format!("Saving numbers setting: {e}")); }
            id!(dk_link_new) => return s.bench_link(true),
            id!(dk_link_end) => return s.bench_link(false),
            id!(dk_reset) => s.confirm_default = true,
            id!(dk_reset_no) => s.confirm_default = false,
            id!(dk_reset_yes) => if std::mem::take(&mut s.confirm_default) { return s.set(Control::DefaultSetup); },
            _ => {}
        }
        Ok(())
    }
}

impl Instrument {
    pub(crate) fn generator_settings(&self) -> Option<generator::Settings> { self.snapshot.as_ref()?.setup.generator }

    /// Switches GEN OUT, which only a confirmed readback allows.
    fn set_generator_output(&mut self, on: bool) -> Result<(), String> {
        let now = self.generator_settings().ok_or("Waiting for the generator readback")?.on;
        if now == on { return Ok(()); }
        self.set(Control::Generator(generator::Change::Output(on), now))
    }

    /// Takes up a protocol with the setup it was left in.
    fn choose_bus(&mut self, protocol: Protocol) {
        if self.bus.config.protocol != protocol { self.bus.configure(self.bus.setup(protocol)); }
        self.desk.bus = true;
        self.dirty = true;
    }

    /// The threshold of the analog lines, or of the pods the bus reads.
    fn step_threshold(&mut self, up: bool) -> Result<(), String> {
        let step = |v: f64| ((v + if up { 0.1 } else { -0.1 }) * 10.).round() / 10.;
        if self.bus.config.uses_analog() {
            let (threshold, hysteresis) = self.bus.level();
            self.bus.set_level((step(threshold.into()) as f32, hysteresis));
            return Ok(());
        }
        let thresholds = self.capture.as_ref().ok_or("No scope connection")?.logic().thresholds.ok_or("Waiting for the pod thresholds")?;
        let pod = self.bus_pod();
        self.set(Control::LogicThreshold(pod as u8 + 1, step(thresholds[pod]).clamp(-15., 15.)))
    }

    /// The pod of the first digital line the bus reads.
    pub(crate) fn bus_pod(&self) -> usize {
        self.bus.config.pins.iter().find_map(|p| if let bus_decode::PinSource::Logic(line) = p { Some(usize::from(*line) / 8) } else { None }).unwrap_or(0)
    }

    /// Keeps the selected channel's waveform in a reference slot, or clears a used one.
    fn save_reference(&mut self, slot: usize) -> Result<(), String> {
        if self.raw.refs.slots[slot].take().is_some() { self.desk.refs[slot] = false; return Ok(()); }
        let frame = self.acquired_record()[self.selected_channel().index()].clone();
        let record = frame.as_deref().and_then(raw_record::Record::capture).ok_or("Waiting for time-aligned samples of this channel")?;
        self.raw.refs.slots[slot] = Some(record);
        self.raw.refs.appearance[slot] = Default::default();
        self.desk.refs[slot] = true;
        Ok(())
    }
}

/// A page in a browser hands out no further ones.
#[cfg(target_arch = "wasm32")]
impl Instrument {
    pub(crate) fn browser_access(&self) -> (Option<String>, (String, String, bool), Option<String>) {
        (None, ("OFF".into(), "Make the link on the scope".into(), false), None)
    }
    fn bench_link(&self, _make: bool) -> Result<(), String> { Err("Make the link on the scope".into()) }
}
