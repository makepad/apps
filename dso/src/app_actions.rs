use super::*;

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        #[cfg(target_os = "macos")]
        if self.logger.actions(cx, &self.ui, &self.panel, actions) { return; }
        self.safe_mode.handle_actions(cx, &self.ui, actions);
        self.handle_usb_gadget(cx,actions);
        if self.handle_audio(cx,actions) { return; }
        self.handle_appearance(cx,actions);
        let clicks = self.panel.clicks(cx, actions);
        let clicked = |id| clicks.as_slice().contains(&id);
        if clicked(id!(reset_cancel)) || clicked(id!(reset_apply)) {
            if inst(cx).confirm_default && clicked(id!(reset_apply)) { self.report(inst(cx).set(Control::DefaultSetup)); }
            edit(cx).confirm_default = false;
            return;
        }
        if self.has_reset_confirm && inst(cx).confirm_default {
            if clicked(id!(settings_close)) { inst(cx).set_focus(true); }
            return;
        }
        if clicked(id!(screen_sync_toggle)) {
            let s = inst(cx);
            s.set_screen_sync(!s.screen_sync_enabled);
        }
        if self.handle_raw_controls(cx, actions) { return; }
        self.handle_logic_actions(cx, actions);
        if let Some(request) = InputSwitchRequest::read(cx, &self.panel, id!(enable_logic), actions) {
            let confirmed = inst(cx).logic_enabled();
            show_input_switch(cx, &self.panel, id!(enable_logic), confirmed);
            if let Some(target) = confirmed.and_then(|on| request.resolve(on)) {
                self.report(inst(cx).set(Control::LogicEnabled(target)));
            } else if confirmed.is_none() && matches!(request, InputSwitchRequest::Toggle) {
                inst(cx).open_logic_settings();
            }
        }
        for &id in clicks.as_slice() { self.instrument_click(cx, id); }
        let dismiss = self.has_settings_modal && self.panel.view(cx, ids!(settings_scrim)).finger_up(actions)
            .is_some_and(|up| up.is_primary_hit() && up.was_tap() && !up.cancelled
                && !self.panel.widget(cx, ids!(settings_sheet)).area().rect(cx).contains(up.abs));
        if clicked(id!(touch_lock_toggle)) || clicked(id!(touch_unlock)) {
            inst(cx).toggle_touch_lock();
            return;
        }
        if clicked(id!(settings_close)) || dismiss {
            inst(cx).set_focus(true);
        } else if clicked(id!(controls_toggle)) {
            let state = inst(cx);
            state.set_focus(!state.focus);
        } else {
            let stage = self.panel.view(cx, ids!(scope_panel));
            let widget = self.panel.widget(cx, ids!(plot));
            let mut plot = widget.borrow_mut::<plot::DsoPlot>();
            if let Some(down) = stage.finger_down(actions).filter(|d| d.is_primary_hit()) {
                if self.pane_accepts_input(cx, down.abs) {
                    // The scope's keys work again after typing in the USB terminal.
                    if self.usb_typing(cx) { cx.set_key_focus(Area::Empty); }
                    if let Some(plot) = plot.as_mut() { plot.start_swipe(cx, down.abs, Some(down.digit_id)); }
                }
            }
            if let Some(mv) = stage.finger_move(actions) {
                if let Some(plot) = plot.as_mut() { plot.move_swipe(cx, mv.abs, Some(mv.digit_id)); }
            }
            if let Some(up) = stage.finger_up(actions) {
                let tap = up.is_over && up.is_primary_hit() && up.was_tap() && !up.cancelled && self.pane_accepts_input(cx, up.abs);
                let consumed = plot.as_mut().is_some_and(|plot| plot.finish_swipe(cx, up.abs, Some(up.digit_id), up.cancelled, tap));
                if tap && !consumed { inst(cx).plot_tap(Instant::now(), up.abs); }
            }
        }
        for &id in clicks.as_slice() {
            match id {
                id!(timing_open) => self.open_channel_page(cx, ChannelPage::Measurements),
                id!(channel_input_open) => self.open_channel_page(cx, ChannelPage::Input),
                id!(channel_input_back) | id!(timing_back) => self.open_channel_page(cx, ChannelPage::Views),
                id!(settings_prev) => self.page_settings_scroll(cx, -1),
                id!(settings_next) => self.page_settings_scroll(cx, 1),
                _ => if let Some(index) = EDIT_TABS.iter().position(|tab| *tab == id) {
                    self.settings_logic = false;
                    self.open_channel_page(cx, ChannelPage::Views);
                    self.settings_channel = Some(CHANNELS[index]);
                    self.settings_system = false;
                    edit(cx).set_trigger_menu(false);
                },
            }
        }
        let ch = if self.has_channel_tabs { self.settings_channel.unwrap_or(Channel::Ch1) } else { inst(cx).selected_channel() };
        self.handle_statistics(cx, actions, ch);
        self.handle_trigger_family(cx, actions);
        self.handle_bus(cx, actions);
        self.handle_generator(cx, actions);
        self.handle_replay(cx, actions);
        self.handle_network(cx, actions);
        self.handle_fra(cx, actions);
        self.handle_fixture(cx, actions);
        for (i, (toggle, _)) in CHANNEL_KEYS.into_iter().enumerate() {
            let Some(request) = InputSwitchRequest::read(cx, &self.panel, toggle, actions) else { continue };
            let command = if self.has_channel_tabs {
                let confirmed = inst(cx).snapshot.as_ref().and_then(|s| s.channel_enabled).map(|enabled| enabled[i]);
                // The native widget has already moved. Display the confirmed
                // hardware state until the next readback acknowledges the command.
                show_input_switch(cx, &self.panel, toggle, confirmed);
                confirmed.and_then(|on| request.resolve(on)).map(|on| Control::ChannelEnabled(CHANNELS[i], on))
            } else { Some(Control::ToggleChannel(CHANNELS[i])) };
            if let Some(command) = command { self.report(inst(cx).set(command)); }
        }
        for id in clicks { self.settings_click(cx, id, ch); }
    }
}

const STEPS: [(LiveId, (Adjustment, i32)); 10] = [
    (id!(v_less), (Adjustment::VerticalScale, -1)), (id!(v_more), (Adjustment::VerticalScale, 1)),
    (id!(t_less), (Adjustment::TimeScale, -1)), (id!(t_more), (Adjustment::TimeScale, 1)),
    (id!(o_less), (Adjustment::Offset, -1)), (id!(o_more), (Adjustment::Offset, 1)),
    (id!(delay_less), (Adjustment::Delay, -1)), (id!(delay_more), (Adjustment::Delay, 1)),
    (id!(trig_lower), (Adjustment::Trigger, -1)), (id!(trig_higher), (Adjustment::Trigger, 1)),
];

impl App {
    fn instrument_click(&mut self, cx: &mut Cx, id: LiveId) {
        let s = inst(cx);
        let mut result = Ok(());
        match id {
            id!(tab_logic) => s.open_logic_settings(),
            id!(auto_setup) => result = s.set(Control::Autoset),
            id!(zero_delay) => result = s.set(Control::DelaySeconds(0.0)),
            id!(zero_offset) => result = s.set(Control::ChannelOffset(self.settings_channel.unwrap_or(Channel::Ch1), 0.0)),
            id!(trigger_mid) => result = s.adjust(Adjustment::Trigger, 0),
            id!(quick_capture) => { s.set_focus(true); s.request_screenshot(); }
            id!(restore_setup) => s.request_default_setup(),
            id!(clear_display) => result = s.clear_display(),
            id!(wave_zoom) => _ = s.toggle_wave_zoom(),
            id!(history_toggle) => _ = s.toggle_record_history(),
            id!(history_prev) => _ = s.step_record_history(-1),
            id!(history_next) => _ = s.step_record_history(1),
            id!(cursor_mode) => if !s.cycle_cursors() { result = Err("Choose a waveform view for cursors".into()); },
            id!(cursor_a_less) => _ = s.adjust_cursor(0, -1),
            id!(cursor_a_more) => _ = s.adjust_cursor(0, 1),
            id!(cursor_b_less) => _ = s.adjust_cursor(1, -1),
            id!(cursor_b_more) => _ = s.adjust_cursor(1, 1),
            _ => if let Some(weight) = choice_of(&WEIGHT_KEYS, id) { s.set_trace_weight(weight); },
        }
        self.report(result);
    }

    fn settings_click(&mut self, cx: &mut Cx, id: LiveId, ch: Channel) {
        let s = inst(cx);
        let command = match id {
            id!(system_tab) => {
                if self.settings_system && !self.settings_logic && !s.trigger_menu {
                    self.appearance_page = display_appearance::Page::System;
                    self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
                }
                self.settings_logic = false;
                self.settings_system = true;
                edit(cx).set_trigger_menu(false);
                return;
            }
            id!(trigger_tab) => {
                self.open_trigger_page(cx, TriggerPage::Main);
                self.settings_logic = false;
                let s = inst(cx);
                s.set_trigger_menu(self.has_channel_tabs || !s.trigger_menu);
                return;
            }
            id!(meter_tab) | id!(scope_tab) => {
                s.set_meter(id == id!(meter_tab));
                s.set_trigger_menu(false);
                s.dirty = true;
                return;
            }
            id!(mode_meter) => { s.set_channel_meter(ch, true); return; }
            id!(unmerge_channel) => { s.unmerge_channel(ch); return; }
            id!(fft_compare_mode) => { s.set_fft_comparison(ch, s.fft_comparison[ch.index()].next()); return; }
            id!(fft_compare_clear) => { s.clear_fft_comparison(ch); return; }
            id!(fft_marker_toggle) => { s.set_fft_markers(ch, !s.fft_markers[ch.index()]); return; }
            id!(depth_less) => { s.set_waterfall_depth(s.waterfall_depth - 0.1); return; }
            id!(depth_more) => { s.set_waterfall_depth(s.waterfall_depth + 0.1); return; }
            id!(trig_arm) | id!(acq_single) => Control::Single,
            id!(trig_force) => Control::ForceTrigger,
            id!(acq_run) => Control::Running(true),
            id!(acq_stop) => Control::Running(false),
            _ => if let Some(ratio) = choice_of(&PROBE_KEYS, id) { Control::ProbeRatio(ch, ratio) }
                else if let Some(band) = choice_of(&BANDWIDTH_KEYS, id) { Control::Bandwidth(ch, band) }
                else if let Some(coupling) = choice_of(&COUPLING_KEYS, id) { Control::ChannelCoupling(ch, coupling) }
                else if let Some(command) = choice_of(&TRIGGER_CHOICES, id) { command }
                else if let Some(i) = CHANNEL_KEYS.iter().position(|(_, select)| *select == id) { Control::SelectChannel(CHANNELS[i]) }
                else if let Some((field, delta)) = choice_of(&STEPS, id) {
                    let own = self.has_channel_tabs && matches!(field, Adjustment::Offset | Adjustment::VerticalScale);
                    return self.report(if own { s.adjust_channel(ch, field, delta) } else { s.adjust(field, delta) });
                } else {
                    if let Some(layout) = choice_of(&LAYOUT_KEYS, id) { s.set_channel_layout(layout); }
                    if let Some(i) = MERGE_KEYS.iter().position(|key| *key == id) { s.merge_channels(ch, CHANNELS[i]); }
                    if let Some(mode) = choice_of(&RENDER_CHOICES, id) {
                        s.set_channel_render_mode(ch, mode);
                        if mode == RenderMode::Multimeter { s.set_focus(true); }
                    }
                    for (axis, keys) in PHASE_SOURCE_KEYS.iter().enumerate() {
                        let Some(i) = keys.iter().position(|key| *key == id) else { continue };
                        let mut pair = s.phase_inputs[ch.index()];
                        if pair[1 - axis] == CHANNELS[i] { pair.swap(0, 1); }
                        else { pair[axis] = CHANNELS[i]; }
                        s.set_phase_inputs(ch, pair);
                    }
                    return;
                },
        };
        self.report(s.set(command));
    }
}

#[cfg(test)]
mod render_mode_tests {
    use super::*;

    #[test]
    fn touch_lock_cancels_pending_tap_and_scale_push_opens_active_input() {
        let mut state = Instrument::default();
        let now = Instant::now();
        state.plot_tap(now, dvec2(100.0, 50.0));
        state.toggle_touch_lock();
        assert!(state.pending_plot_tap.is_none());
        assert!(state.touch_locked && state.focus && state.overlays_visible);
        state.toggle_touch_lock();
        assert!(!state.touch_locked);
        state.remember_channel(Some(Channel::Ch3));
        state.set_trigger_menu(true);
        state.open_channel_settings();
        assert!(!state.focus && !state.trigger_menu);
        assert_eq!(state.requested_channel_tab, Some(Channel::Ch3));
    }

    #[test]
    fn taps_keep_numbers_fixed_and_only_a_double_tap_on_the_same_channel_opens_settings() {
        for visible in [true, false] {
            let mut s = Instrument { overlays_visible: visible, ..Default::default() };
            let start = Instant::now();
            let pos = dvec2(84., 64.);
            s.plot_tap(start, pos);
            s.remember_channel(Some(Channel::Ch2));
            s.plot_tap(start + Duration::from_millis(80), pos);
            assert!(s.focus);
            s.plot_tap(start + Duration::from_secs(1), pos);
            assert!(s.focus);
            s.plot_tap(start + Duration::from_millis(1120), pos);
            assert!(!s.focus);
            assert_eq!(s.overlays_visible, visible);
        }
    }

    #[test]
    fn settings_reverses_from_its_current_position_and_stops_at_rest() {
        let mut motion = SettingsMotion::default();
        let start = Instant::now();
        assert!(!motion.advance(false, start));
        assert!(motion.advance(true, start));
        let midway = start + Duration::from_millis(55);
        assert!(motion.advance(true, midway));
        let held = motion.amount;
        assert!((held - 0.5).abs() < 1e-6);
        assert!(motion.advance(false, midway));
        assert_eq!(motion.amount, held);
        assert!(motion.advance(false, midway + Duration::from_millis(110)));
        assert_eq!(motion.amount, 0.0);
        assert!(!motion.advance(false, midway + Duration::from_secs(1)));
    }

    #[test]
    fn settings_keeps_its_texture_until_the_closing_fade_finishes() {
        let mut sheet = SettingsMotion::default();
        let start = Instant::now();
        assert!(!sheet.advance(false, start) && sheet.started.is_none());
        assert!(!sheet.caches_controls());
        sheet.advance(true, start);
        assert!(sheet.started.is_some());
        assert!(sheet.caches_controls());
        sheet.advance(true, start + Duration::from_millis(120));
        assert!(sheet.started.is_none() && sheet.amount == 1.);
        assert!(sheet.caches_controls());
        sheet.advance(false, start + Duration::from_millis(121));
        assert!(sheet.started.is_some());
        assert!(sheet.caches_controls());
        sheet.advance(false, start + Duration::from_millis(250));
        assert!(sheet.started.is_none() && sheet.amount == 0.);
        assert!(!sheet.caches_controls());
    }

    #[test]
    fn explicit_panes_survive_mode_changes_and_split_only_the_requested_member() {
        let mut s = Instrument::default();
        let snapshot = |mask| Arc::new(Snapshot {
            channel_enabled: Some(mask), active_channel: Some(Channel::Ch1),
            setup: Default::default(), frames: Default::default(), frame: None, trigger: None, ethernet_ip: None, status: "Connected".into(),
        });
        s.accept_snapshot(snapshot([true; 4]));
        assert_eq!(s.view_groups, [0, 1, 2, 3]);
        assert!(s.merge_channels(Channel::Ch3, Channel::Ch2));
        assert!(s.merge_channels(Channel::Ch4, Channel::Ch1));
        for preset in RenderMode::ALL {
            s.set_channel_render_mode(Channel::Ch3, preset);
            assert_eq!(s.view_groups, [0, 1, 1, 0]);
        }
        s.focus_pane_channel(Channel::Ch3);
        s.focus_pane_channel(Channel::Ch4);
        assert_eq!(s.pane_primary(0b0110), Channel::Ch3.index());
        s.accept_snapshot(snapshot([true, false, true, true]));
        assert!(!s.merge_channels(Channel::Ch1, Channel::Ch2));
        assert_eq!(s.view_groups, [0, 1, 1, 0]);
        assert!(s.merge_channels(Channel::Ch1, Channel::Ch3));
        assert_eq!(s.view_groups, [0; 4]);
        s.unmerge_channel(Channel::Ch1);
        assert_eq!(s.view_groups, [0, 1, 1, 1]);
        s.toggle_channel_pair(Channel::Ch3, Channel::Ch4).unwrap();
        assert_eq!(s.view_groups, [0, 1, 1, 3]);
        assert_eq!(s.selected_channel(), Channel::Ch3);
    }

    #[test]
    fn panel_channels_select_before_disabling_and_route_fast_following_detents() {
        let mut s = Instrument::default();
        let snapshot = |active, mask| Arc::new(Snapshot {
            channel_enabled: Some(mask), active_channel: active, setup: Default::default(),
            frames: Default::default(), frame: None, trigger: None, ethernet_ip: None, status: "Connected".into(),
        });
        use Channel::{Ch1, Ch2, Ch3};
        let both = [true, true, false, false];
        s.accept_snapshot(snapshot(Some(Ch1), both));
        for (key, expected, selected) in [
            (Ch2, Control::FocusChannel(Ch2), Ch2),
            (Ch1, Control::FocusChannel(Ch1), Ch1),
            (Ch3, Control::SelectChannel(Ch3), Ch3),
            (Ch3, Control::ChannelEnabled(Ch3, false), Ch1),
            (Ch2, Control::FocusChannel(Ch2), Ch2),
            (Ch2, Control::ChannelEnabled(Ch2, false), Ch1),
        ] {
            let command = s.channel_key_control(key).unwrap();
            assert_eq!(command, expected);
            s.note_channel_control(command);
            assert_eq!(s.selected_channel(), selected);
        }
        // Turn the last input off and press again before either edit is read back.
        let off = s.channel_key_control(Ch1).unwrap();
        assert_eq!(off, Control::ChannelEnabled(Ch1, false));
        s.note_channel_control(off);
        assert_eq!(s.control_channel_mask(), Some([false; 4]));
        assert!(s.adjust(Adjustment::VerticalScale, 1).is_err());
        let on = s.channel_key_control(Ch1).unwrap();
        assert_eq!(on, Control::SelectChannel(Ch1));
        s.note_channel_control(on);
        assert_eq!(s.selected_channel(), Ch1);
        s.accept_snapshot(snapshot(Some(Ch1), [true, false, false, false]));
        assert!(s.pending_channel_mask.is_none());
    }

    #[test]
    fn dial_prefers_tapped_input_and_falls_back_when_it_is_disabled() {
        let mut instrument = Instrument::default();
        let snapshot = |mask| Arc::new(Snapshot {
            channel_enabled: Some(mask), active_channel: Some(Channel::Ch1),
            setup: Default::default(), frames: Default::default(), frame: None, trigger: None, ethernet_ip: None, status: "Connected".into(),
        });
        instrument.accept_snapshot(snapshot([true, true, false, false]));
        instrument.set_channel_render_mode(Channel::Ch1, RenderMode::Trace);
        instrument.set_channel_render_mode(Channel::Ch2, RenderMode::Trace);
        instrument.turn_mode_dial(1);
        assert!(instrument.focus_pane_channel(Channel::Ch2));
        assert!(!instrument.focus_pane_channel(Channel::Ch3));
        instrument.accept_snapshot(snapshot([true, true, false, false]));
        instrument.turn_mode_dial(1);
        assert_eq!(instrument.channel_view_name(Channel::Ch2), "trace");
        instrument.turn_mode_dial(1);
        assert_eq!(instrument.channel_view_name(Channel::Ch2), "phosphor");
        assert_eq!(instrument.channel_view_name(Channel::Ch1), "trace");
        instrument.accept_snapshot(snapshot([true, false, false, false]));
        assert_eq!(instrument.selected_channel(), Channel::Ch1);
        instrument.turn_mode_dial(2);
        assert_eq!(instrument.channel_view_name(Channel::Ch1), "phosphor");
    }

    #[test]
    fn mode_dial_requires_two_signed_detents() {
        let mut instrument = Instrument::default();
        instrument.set_render_mode(RenderMode::Trace);
        for delta in [1, -1, -1] {
            instrument.turn_mode_dial(delta);
            assert_eq!(instrument.render_mode(), RenderMode::Trace);
        }
        instrument.turn_mode_dial(-1);
        assert_eq!(instrument.preset(Channel::Ch1), Preset::Wave(RenderMode::Multimeter));
        instrument.turn_mode_dial(3);
        assert_eq!(instrument.render_mode(), RenderMode::Trace);
        instrument.turn_mode_dial(1);
        assert_eq!(instrument.render_mode(), RenderMode::Phosphor);
        instrument.turn_mode_dial(1);
        instrument.set_render_mode(RenderMode::Waterfall);
        instrument.turn_mode_dial(1);
        assert_eq!(instrument.render_mode(), RenderMode::Waterfall);
    }

    #[test]
    fn modes_and_drawer_have_one_effective_selection() {
        let mut instrument = Instrument::default();
        assert!(instrument.focus);
        assert_eq!(instrument.render_mode(), RenderMode::Surface);
        assert_eq!(RENDER_CHOICES.map(|(_, mode)| mode), RenderMode::ALL);
        assert_eq!(RenderMode::ALL.map(RenderMode::name),
            ["trace", "phosphor", "waterfall", "surface", "spectrum", "spectrum_scroll", "spectrum_flyout", "xy", "multimeter"]);
        for (_, mode) in RENDER_CHOICES {
            instrument.set_render_mode(mode);
            assert_eq!(RenderMode::from_name(mode.name()), Some(mode));
            assert_eq!(mode.is_spectrum(), matches!(mode, RenderMode::Spectrum | RenderMode::SpectrumScroll | RenderMode::SpectrumFlyout));
            assert_eq!(instrument.render_mode().is_3d(),
                matches!(mode, RenderMode::Waterfall | RenderMode::Surface | RenderMode::SpectrumFlyout));
        }
        instrument.set_trigger_menu(true);
        assert!(instrument.trigger_menu && !instrument.focus);
        instrument.set_focus(true);
        assert!(instrument.focus && !instrument.trigger_menu);
        assert_eq!(RenderMode::from_name("3d"), None);
        assert_eq!(RenderMode::from_name("fft"), Some(RenderMode::Spectrum));
        assert_eq!(RenderMode::from_name("fft_scroll"), Some(RenderMode::SpectrumScroll));
        assert_eq!(RenderMode::from_name("fft_flyout"), Some(RenderMode::SpectrumFlyout));
    }

    #[test]
    fn selecting_a_channel_view_preserves_the_other_inputs() {
        let mut s = Instrument::default();
        s.set_render_mode(RenderMode::Trace);
        s.set_channel_render_mode(Channel::Ch3, RenderMode::SpectrumFlyout);
        s.set_channel_meter(Channel::Ch3, true);
        assert_eq!(s.channel_view_name(Channel::Ch3), "meter");
        assert_eq!(s.channel_view_name(Channel::Ch1), "trace");
        s.set_channel_meter(Channel::Ch3, false);
        assert_eq!(s.channel_view_name(Channel::Ch3), "spectrum_flyout");
        s.set_channel_layout(ChannelLayout::Columns);
        s.set_channel_layout(ChannelLayout::Overlay);
        s.set_channel_layout(s.last_multiview);
        assert_eq!(s.channel_layout, ChannelLayout::Columns);
        assert_eq!(RenderMode::from_name("framebuffer_surface"), Some(RenderMode::Surface));
        assert_eq!(RenderMode::from_name("framebuffer_waterfall"), Some(RenderMode::Waterfall));
    }

    #[test]
    fn spectral_flyout_uses_the_shared_perspective_depth() {
        let mut instrument = Instrument::default();
        instrument.set_render_mode(RenderMode::SpectrumScroll);
        instrument.dirty = false;
        instrument.set_waterfall_depth(1.25);
        assert_eq!(instrument.waterfall_depth, 1.0);
        assert!(!instrument.dirty);
        instrument.set_render_mode(RenderMode::SpectrumFlyout);
        assert_eq!(instrument.waterfall_depth, 1.0);
        instrument.dirty = false;
        instrument.set_waterfall_depth(0.1);
        assert_eq!(instrument.waterfall_depth, 0.2);
        assert!(instrument.dirty);
    }
}
