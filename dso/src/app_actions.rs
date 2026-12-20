use super::*;

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        #[cfg(target_os = "macos")]
        if self.logger.actions(cx, &self.ui, &self.panel, actions) { return; }
        self.safe_mode.handle_actions(cx, &self.ui, actions);
        if self.handle_usb_gadget(cx,actions) { return; }
        if self.handle_audio(cx,actions) { return; }
        self.handle_appearance(cx,actions);
        let panel = self.panel.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(reset_cancel)) || clicked(cx, ids!(reset_apply)) {
            let apply = clicked(cx, ids!(reset_apply));
            let s = cx.get_global::<Instrument>();
            if s.confirm_default && apply {
                if let Err(err) = s.set(Control::DefaultSetup) { self.last_error = Some((Instant::now(), err)); }
            }
            s.confirm_default = false;
            s.dirty = true;
            return;
        }
        if self.has_reset_confirm && cx.get_global::<Instrument>().confirm_default {
            if clicked(cx, ids!(settings_close)) { cx.get_global::<Instrument>().set_focus(true); }
            return;
        }
        if clicked(cx, ids!(screen_sync_toggle)) {
            let s = cx.get_global::<Instrument>();
            s.set_screen_sync(!s.screen_sync_enabled);
        }
        if self.handle_raw_controls(cx, actions) { return; }
        self.handle_logic_actions(cx, actions);
        if clicked(cx, ids!(tab_logic)) { cx.get_global::<Instrument>().open_logic_settings(); }
        if let Some(request) = InputSwitchRequest::read(cx, &panel, ids!(enable_logic), actions) {
            let confirmed = cx.get_global::<Instrument>().logic_enabled();
            show_input_switch(cx, &panel, ids!(enable_logic), confirmed);
            if let Some(target) = confirmed.and_then(|on| request.resolve(on)) {
                if let Err(e) = cx.get_global::<Instrument>().set(Control::LogicEnabled(target)) {
                    self.last_error = Some((Instant::now(), e));
                }
            } else if confirmed.is_none() && matches!(request, InputSwitchRequest::Toggle) {
                cx.get_global::<Instrument>().open_logic_settings();
            }
        }
        for (id, c) in [(ids!(auto_setup), Control::Autoset), (ids!(zero_delay), Control::DelaySeconds(0.0))] {
            if clicked(cx, id) {
                if let Err(e) = cx.get_global::<Instrument>().set(c) { self.last_error = Some((Instant::now(), e)); }
            }
        }
        if clicked(cx, ids!(zero_offset)) {
            let s = cx.get_global::<Instrument>();
            let ch = self.settings_channel.unwrap_or(Channel::Ch1);
            if let Err(e) = s.set(Control::ChannelOffset(ch, 0.0)) { self.last_error = Some((Instant::now(), e)); }
        }
        if clicked(cx, ids!(trigger_mid)) {
            if let Err(e) = cx.get_global::<Instrument>().adjust(Adjustment::Trigger, 0) { self.last_error = Some((Instant::now(), e)); }
        }
        if clicked(cx, ids!(quick_capture)) {
            let s = cx.get_global::<Instrument>(); s.set_focus(true); s.request_screenshot();
        }
        if clicked(cx, ids!(restore_setup)) { cx.get_global::<Instrument>().request_default_setup(); }
        if clicked(cx, ids!(clear_display)) {
            if let Err(e) = cx.get_global::<Instrument>().clear_display() { self.last_error = Some((Instant::now(), e)); }
        }
        for (id, weight) in [(ids!(weight_fine),1.),(ids!(weight_normal),2.5),(ids!(weight_bold),4.),(ids!(weight_max),6.)] {
            if clicked(cx,id) { cx.get_global::<Instrument>().set_trace_weight(weight); }
        }
        if clicked(cx, ids!(wave_zoom)) { cx.get_global::<Instrument>().toggle_wave_zoom(); }
        if clicked(cx, ids!(history_toggle)) { cx.get_global::<Instrument>().toggle_record_history(); }
        for (id, dir) in [(ids!(history_prev), -1), (ids!(history_next), 1)] {
            if clicked(cx, id) { cx.get_global::<Instrument>().step_record_history(dir); }
        }
        if clicked(cx, ids!(cursor_mode)) {
            if !cx.get_global::<Instrument>().cycle_cursors() { self.last_error = Some((Instant::now(), "Choose a waveform view for cursors".into())); }
        }
        for (id, cursor, dir) in [(ids!(cursor_a_less), 0,-1), (ids!(cursor_a_more),0,1),
            (ids!(cursor_b_less),1,-1), (ids!(cursor_b_more),1,1)] {
            if clicked(cx,id) { cx.get_global::<Instrument>().adjust_cursor(cursor,dir); }
        }
        let dismiss = self.has_settings_modal && self.panel.view(cx, ids!(settings_scrim)).finger_up(actions)
            .is_some_and(|up| up.is_primary_hit() && up.was_tap() && !up.cancelled
                && !self.panel.widget(cx, ids!(settings_sheet)).area().rect(cx).contains(up.abs));
        if clicked(cx, ids!(touch_lock_toggle)) || clicked(cx, ids!(touch_unlock)) {
            cx.get_global::<Instrument>().toggle_touch_lock();
            return;
        }
        if clicked(cx, ids!(settings_close)) || dismiss {
            cx.get_global::<Instrument>().set_focus(true);
        } else if clicked(cx, ids!(controls_toggle)) {
            let state = cx.get_global::<Instrument>();
            state.set_focus(!state.focus);
        } else {
            let stage = self.panel.view(cx, ids!(scope_panel));
            let widget = self.panel.widget(cx, ids!(plot));
            let mut plot = widget.borrow_mut::<plot::DsoPlot>();
            if let Some(down) = stage.finger_down(actions).filter(|d| d.is_primary_hit()) {
                if self.pane_accepts_input(cx, down.abs) {
                    if let Some(plot) = plot.as_mut() { plot.start_swipe(cx, down.abs, Some(down.digit_id)); }
                }
            }
            if let Some(mv) = stage.finger_move(actions) {
                if let Some(plot) = plot.as_mut() { plot.move_swipe(cx, mv.abs, Some(mv.digit_id)); }
            }
            if let Some(up) = stage.finger_up(actions) {
                let tap = up.is_over && up.is_primary_hit() && up.was_tap() && !up.cancelled && self.pane_accepts_input(cx, up.abs);
                let consumed = plot.as_mut().is_some_and(|plot| plot.finish_swipe(cx, up.abs, Some(up.digit_id), up.cancelled, tap));
                if tap && !consumed { cx.get_global::<Instrument>().plot_tap(Instant::now(), up.abs); }
            }
        }
        for (index, id) in EDIT_TABS.into_iter().enumerate() {
            if clicked(cx, id) {
                self.settings_logic = false;
                self.open_channel_page(cx, ChannelPage::Views);
                self.settings_channel = Some(CHANNELS[index]);
                self.settings_system = false;
                let state = cx.get_global::<Instrument>();
                state.set_trigger_menu(false);
                state.dirty = true;
            }
        }
        for (id, page) in [(ids!(timing_open), ChannelPage::Measurements), (ids!(channel_input_open), ChannelPage::Input),
            (ids!(channel_input_back), ChannelPage::Views), (ids!(timing_back), ChannelPage::Views)] {
            if clicked(cx, id) { self.open_channel_page(cx, page); }
        }
        for (id, direction) in [(ids!(settings_prev), -1), (ids!(settings_next), 1)] {
            if clicked(cx, id) { self.page_settings_scroll(cx, direction); }
        }
        let edit = if self.has_channel_tabs { self.settings_channel.unwrap_or(Channel::Ch1) }
            else { cx.get_global::<Instrument>().selected_channel() };
        self.handle_statistics(cx, actions, edit);
        self.handle_trigger_family(cx, actions);
        self.handle_bus(cx, actions);
        self.handle_generator(cx, actions);
        self.handle_replay(cx, actions);
        self.handle_network(cx, actions);
        self.handle_fra(cx, actions);
        self.handle_fixture(cx, actions);
        if clicked(cx, ids!(system_tab)) {
            if self.settings_system && !self.settings_logic && !cx.get_global::<Instrument>().trigger_menu {
                self.appearance_page = display_appearance::Page::System;
                self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
            }
            self.settings_logic = false;
            self.settings_system = true;
            let state = cx.get_global::<Instrument>();
            state.set_trigger_menu(false);
            state.dirty = true;
        }
        if clicked(cx, ids!(mode_meter)) { cx.get_global::<Instrument>().set_channel_meter(edit, true); }
        if clicked(cx, ids!(meter_tab)) || clicked(cx, ids!(scope_tab)) {
            let meter = clicked(cx, ids!(meter_tab));
            let state = cx.get_global::<Instrument>();
            state.set_meter(meter);
            state.set_trigger_menu(false);
            state.dirty = true;
        }
        for (id, layout) in LAYOUT_KEYS {
            if clicked(cx, id) { cx.get_global::<Instrument>().set_channel_layout(layout); }
        }
        for (target, id) in CHANNELS.into_iter().zip(MERGE_KEYS) {
            if clicked(cx, id) {
                let s = cx.get_global::<Instrument>();
                s.merge_channels(edit, target);
            }
        }
        if clicked(cx, ids!(unmerge_channel)) {
            let s = cx.get_global::<Instrument>();
            s.unmerge_channel(edit);
        }
        for (i, (toggle, select)) in CHANNEL_KEYS.iter().enumerate() {
            let cmd = if let Some(request) = InputSwitchRequest::read(cx, &panel, toggle, actions) {
                let ch = CHANNELS[i];
                if self.has_channel_tabs {
                    let confirmed = cx.get_global::<Instrument>().snapshot.as_ref().and_then(|s| s.channel_enabled)
                        .map(|enabled| enabled[i]);
                    // The native widget has already moved. Display the confirmed
                    // hardware state until the next readback acknowledges the command.
                    show_input_switch(cx, &panel, toggle, confirmed);
                    confirmed.and_then(|on| request.resolve(on)).map(|on| Control::ChannelEnabled(ch, on))
                } else { Some(Control::ToggleChannel(ch)) }
            }
                else if clicked(cx, select) { Some(Control::SelectChannel(CHANNELS[i])) } else { None };
            if let Some(cmd) = cmd {
                if let Err(e) = cx.get_global::<Instrument>().set(cmd) { self.last_error = Some((Instant::now(), e)); }
            }
        }
        if clicked(cx, ids!(fft_compare_mode)) {
            let s = cx.get_global::<Instrument>();
            s.set_fft_comparison(edit, s.fft_comparison[edit.index()].next());
        }
        if clicked(cx, ids!(fft_compare_clear)) { cx.get_global::<Instrument>().clear_fft_comparison(edit); }
        if clicked(cx, ids!(fft_marker_toggle)) {
            let state = cx.get_global::<Instrument>();
            state.set_fft_markers(edit, !state.fft_markers[edit.index()]);
        }
        for (axis, keys) in PHASE_SOURCE_KEYS.iter().enumerate() {
            for (i, id) in keys.iter().enumerate() {
                if clicked(cx, id) {
                    let state = cx.get_global::<Instrument>();
                    let mut pair = state.phase_inputs[edit.index()];
                    if pair[1 - axis] == CHANNELS[i] { pair.swap(0, 1); }
                    else { pair[axis] = CHANNELS[i]; }
                    state.set_phase_inputs(edit, pair);
                }
            }
        }
        for (id, mode) in RENDER_CHOICES {
            if clicked(cx, id) {
                let s = cx.get_global::<Instrument>();
                s.set_channel_render_mode(edit, mode);
                if mode == RenderMode::Multimeter { s.set_focus(true); }
            }
        }
        for (id, step) in [(ids!(depth_less), -0.1), (ids!(depth_more), 0.1)] {
            if clicked(cx, id) {
                let state = cx.get_global::<Instrument>();
                state.set_waterfall_depth(state.waterfall_depth + step);
            }
        }
        if clicked(cx, ids!(trigger_tab)) {
            self.open_trigger_page(cx, TriggerPage::Main);
            self.settings_logic = false;
            let state = cx.get_global::<Instrument>();
            state.set_trigger_menu(self.has_channel_tabs || !state.trigger_menu);
        }
        let front_end = [
            (&ids!(probe_1)[..], Control::ProbeRatio(edit, 1.0)), (&ids!(probe_10)[..], Control::ProbeRatio(edit, 10.0)),
            (&ids!(bw_full)[..], Control::Bandwidth(edit, input_options::Bandwidth::Full)),
            (&ids!(bw_20)[..], Control::Bandwidth(edit, input_options::Bandwidth::Megahertz(20))),
            (&ids!(bw_auto)[..], Control::Bandwidth(edit, input_options::Bandwidth::Auto)),
        ];
        let addressed = COUPLING_KEYS.into_iter().map(|(id, v)| (id, Control::ChannelCoupling(edit, v)));
        let acquisition: [(&[LiveId], Control); 3] = [(ids!(acq_run), Control::Running(true)), (ids!(acq_stop), Control::Running(false)),
            (ids!(acq_single), Control::Single)];
        for (id, command) in TRIGGER_CHOICES.into_iter().chain(TRIGGER_ACTIONS).chain(addressed).chain(front_end).chain(acquisition) {
            if clicked(cx, id) {
                if let Err(error) = cx.get_global::<Instrument>().set(command) {
                    self.last_error = Some((Instant::now(), error));
                }
            }
        }
        for (id, field, delta) in [
            (ids!(v_less), Adjustment::VerticalScale, -1), (ids!(v_more), Adjustment::VerticalScale, 1),
            (ids!(t_less), Adjustment::TimeScale, -1), (ids!(t_more), Adjustment::TimeScale, 1),
            (ids!(o_less), Adjustment::Offset, -1), (ids!(o_more), Adjustment::Offset, 1),
            (ids!(delay_less), Adjustment::Delay, -1), (ids!(delay_more), Adjustment::Delay, 1),
            (ids!(trig_lower), Adjustment::Trigger, -1), (ids!(trig_higher), Adjustment::Trigger, 1),
        ] {
            if clicked(cx, id) {
                let state = cx.get_global::<Instrument>();
                let change = if self.has_channel_tabs && matches!(field, Adjustment::Offset | Adjustment::VerticalScale) {
                    state.adjust_channel(edit, field, delta)
                } else { state.adjust(field, delta) };
                if let Err(e) = change {
                    self.last_error = Some((Instant::now(), e));
                }
            }
        }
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
