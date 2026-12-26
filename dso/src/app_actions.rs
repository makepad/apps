use super::*;

/// A finger that came and went where it was: a view's own swipe begins eight points away.
pub(super) fn is_tap(up: &FingerUpEvent) -> bool {
    up.is_over && up.is_primary_hit() && !up.cancelled && up.time - up.capture_time < 0.5 && up.abs_start.distance(&up.abs) < 8.
}

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        #[cfg(target_os = "macos")]
        if self.logger.actions(cx, &self.ui, &self.panel, actions) { return; }
        self.safe_mode.handle_actions(cx, &self.ui, actions);
        self.handle_usb_gadget(cx,actions);
        self.handle_ascii(cx, actions);
        if self.handle_audio(cx,actions) { return; }
        if inst(cx).desk.on && inst(cx).raw.source.is_none() && !inst(cx).fixture.open {
            self.handle_desktop(cx, actions);
            return;
        }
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
        if self.handle_raw_controls(cx, actions) { return; }
        self.handle_logic_actions(cx, actions);
        if let Some(request) = InputSwitchRequest::read(cx, &self.panel, id!(enable_logic), actions) {
            let confirmed = inst(cx).logic_enabled();
            show_input_switch(cx, &self.panel, id!(enable_logic), confirmed);
            if self.has_channel_tabs {
                self.tap_input(cx, Page::Logic);
            } else if let Some(target) = confirmed.and_then(|on| request.resolve(on)) {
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
            // On the Views page the sheet's stage lies over the scope and takes its touches.
            let stage = self.panel.view(cx, if self.scope_stage.is_some() { ids!(settings_stage) } else { ids!(scope_panel) });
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
                let tap = is_tap(&up) && self.pane_accepts_input(cx, up.abs);
                let rotate_taps = if up.was_tap() { up.tap_count } else { 0 };
                let consumed = plot.as_mut().is_some_and(|plot| {
                    plot.release_rotate(cx, up.abs, up.digit_id, rotate_taps, up.cancelled)
                        || plot.finish_swipe(cx, up.abs, Some(up.digit_id), up.cancelled, tap)
                });
                if tap && !consumed && self.scope_stage.is_none() { inst(cx).plot_tap(up.time, up.abs); }
            }
            // The other panes of the scope screen open Settings with the same double tap.
            for pane in [ids!(logic_pane), ids!(meter_panel), ids!(usb_gadget_workspace)] {
                let Some(up) = self.panel.view(cx, pane).finger_up(actions).filter(is_tap) else { continue };
                if inst(cx).focus && !self.on_usb_control(cx, up.abs) { inst(cx).plot_tap(up.time, up.abs); }
            }
        }
        for &id in clicks.as_slice() {
            match id {
                id!(timing_open) => self.open_channel_page(cx, ChannelPage::Measurements),
                id!(view_tools_open) => self.open_channel_page(cx, ChannelPage::Tools),
                id!(settings_back) => _ = self.settings_back(cx),
                id!(views_tab) => self.select_settings_page(cx, Page::Views),
                id!(views_edit) | id!(views_tools) => {
                    let ch = inst(cx).selected_channel();
                    self.select_settings_page(cx, Page::Channel(ch));
                    if id == id!(views_tools) { self.open_channel_page(cx, ChannelPage::Tools); }
                }
                id!(tab_logic) if self.has_channel_tabs => self.tap_input(cx, Page::Logic),
                id!(tab_usb) => self.tap_input(cx, Page::Usb),
                id!(settings_prev) => self.page_settings_scroll(cx, -1),
                id!(settings_next) => self.page_settings_scroll(cx, 1),
                _ => if let Some(index) = EDIT_TABS.iter().position(|tab| *tab == id) {
                    self.tap_input(cx, Page::Channel(CHANNELS[index]));
                },
            }
        }
        let ch = self.edited_channel(inst(cx));
        self.handle_statistics(cx, actions, ch);
        self.handle_trigger_family(cx, actions);
        self.handle_bus(cx, actions);
        self.handle_generator(cx, actions);
        self.handle_replay(cx, actions);
        self.handle_network(cx, actions);
        self.handle_fra(cx, actions);
        self.handle_fixture(cx, actions);
        for (i, (toggle, _)) in CHANNEL_KEYS.into_iter().enumerate() {
            if InputSwitchRequest::read(cx, &self.panel, toggle, actions).is_none() { continue; }
            if self.has_channel_tabs { self.tap_input(cx, Page::Channel(CHANNELS[i])); }
            else { self.report(inst(cx).set(Control::ToggleChannel(CHANNELS[i]))); }
        }
        if InputSwitchRequest::read(cx, &self.panel, id!(enable_usb), actions).is_some() { self.tap_input(cx, Page::Usb); }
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
            id!(tab_logic) if !self.has_channel_tabs => s.open_logic_settings(),
            id!(auto_setup) | id!(acq_autoset) => result = s.set(Control::Autoset),
            id!(zero_delay) => result = s.set(Control::DelaySeconds(0.0)),
            id!(zero_offset) => result = s.set(Control::ChannelOffset(self.settings_channel.unwrap_or(Channel::Ch1), 0.0)),
            id!(trigger_mid) => result = s.adjust(Adjustment::Trigger, 0),
            id!(quick_capture) | id!(acq_capture) => { s.set_focus(true); s.request_screenshot(); }
            id!(restore_setup) => s.request_default_setup(),
            id!(views_ascii) | id!(ascii_toggle) | id!(bus_ascii) => s.toggle_ascii(),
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
        if self.signal_click(cx, id, ch) { return; }
        let s = inst(cx);
        let command = match id {
            id!(system_tab) => {
                self.select_settings_page(cx, Page::System);
                return;
            }
            id!(trigger_tab) => {
                if self.has_channel_tabs { self.select_settings_page(cx, Page::Trigger); }
                else {
                    self.open_trigger_page(cx, TriggerPage::Main);
                    let s = inst(cx);
                    s.set_trigger_menu(!s.trigger_menu);
                }
                return;
            }
            id!(meter_tab) | id!(scope_tab) => {
                s.set_meter(id == id!(meter_tab));
                s.set_trigger_menu(false);
                s.dirty = true;
                return;
            }
            id!(views_prev) | id!(views_next) => { s.set_preset(ch, s.swipe_neighbor(ch, id == id!(views_next))); return; }
            id!(view_earlier) | id!(view_later) => {
                let view = s.preset(ch);
                return self.edit_swipe_set(cx, ch, |set| set.shift(view, id == id!(view_later)));
            }
            id!(mode_meter) => { s.set_channel_meter(ch, true); return; }
            id!(unmerge_channel) => { s.unmerge_channel(ch); return; }
            id!(fft_style_2d) => { s.set_spectrum_view(ch, plot::SpectrumView::Trace); return; }
            id!(fft_style_surface) => { s.set_spectrum_view(ch, plot::SpectrumView::Surface); return; }
            id!(fft_style_waterfall) => { s.set_spectrum_view(ch, plot::SpectrumView::Waterfall); return; }
            id!(fft_compare_mode) => { s.set_fft_comparison(ch, s.fft_comparison[ch.index()].next()); return; }
            id!(fft_compare_clear) => { s.clear_fft_comparison(ch); return; }
            id!(fft_marker_toggle) => { s.set_fft_markers(ch, !s.fft_markers[ch.index()]); return; }
            id!(depth_less) => { s.set_waterfall_depth(s.waterfall_depth - 0.1); return; }
            id!(depth_more) => { s.set_waterfall_depth(s.waterfall_depth + 0.1); return; }
            id!(trig_arm) | id!(acq_single) | id!(quick_single) => Control::Single,
            id!(trig_force) => Control::ForceTrigger,
            id!(acq_run) | id!(quick_run) => Control::Running(true),
            id!(acq_stop) | id!(quick_stop) => Control::Running(false),
            _ => if let Some(band) = choice_of(&BANDWIDTH_KEYS, id) { Control::Bandwidth(ch, band) }
                else if let Some(coupling) = choice_of(&COUPLING_KEYS, id) { Control::ChannelCoupling(ch, coupling) }
                else if let Some(command) = choice_of(&TRIGGER_CHOICES, id) { command }
                else if let Some(i) = CHANNEL_KEYS.iter().position(|(_, select)| *select == id) { Control::SelectChannel(CHANNELS[i]) }
                else if let Some((field, delta)) = choice_of(&STEPS, id) {
                    let own = self.has_channel_tabs && matches!(field, Adjustment::Offset | Adjustment::VerticalScale);
                    return self.report(if own { s.adjust_channel(ch, field, delta) } else { s.adjust(field, delta) });
                } else {
                    if let Some(layout) = choice_of(&LAYOUT_KEYS, id) { s.set_channel_layout(layout); }
                    if let Some(i) = PANE_KEYS.iter().position(|key| *key == id) {
                        let result = s.toggle_in_pane(ch, CHANNELS[i]);
                        return self.report(result);
                    }
                    if let Some(kind) = choice_of(&PANE_OVERLAY_KEYS, id) {
                        let result = s.set_pane_overlay(ch, kind, !s.pane_overlay(ch, kind));
                        return self.report(result);
                    }
                    if let Some(i) = MERGE_KEYS.iter().position(|key| *key == id) { s.merge_channels(ch, CHANNELS[i]); }
                    if let Some(i) = app_display::SET_KEYS.iter().position(|key| *key == id) {
                        if let Some(&view) = s.swipe_sets[ch.index()].views().get(i) { s.set_preset(ch, view); }
                    }
                    if let Some(&(.., view)) = GALLERY.iter().find(|(_, badge, _)| *badge == id) {
                        return self.edit_swipe_set(cx, ch, |set| set.toggle(view));
                    }
                    if let Some(mode) = choice_of(&RENDER_CHOICES, id) {
                        s.set_channel_render_mode(ch, mode);
                        if mode == RenderMode::Multimeter && !self.has_channel_tabs { s.set_focus(true); }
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

    pub(super) fn edit_swipe_set(&mut self, cx: &mut Cx, ch: Channel, change: impl FnOnce(&mut SwipeSet) -> bool) {
        let s = edit(cx);
        if !change(&mut s.swipe_sets[ch.index()]) { return; }
        let saved = display_appearance::save_swipe_sets(&s.swipe_sets);
        self.report(saved.map_err(|err| format!("Saving swipe sets: {err}")));
    }

    /// A tap on an input's tab or on the switch in it.
    fn tap_input(&mut self, cx: &mut Cx, page: Page) {
        let toggle = self.tap_input_tab(cx, page);
        let s = inst(cx);
        let (id, confirmed) = match page {
            Page::Channel(ch) => (CHANNEL_KEYS[ch.index()].0, s.snapshot.as_ref().and_then(|s| s.channel_enabled).map(|on| on[ch.index()])),
            Page::Logic => (id!(enable_logic), s.logic_enabled()),
            _ => (id!(enable_usb), Some(s.usb_gadget.open)),
        };
        if let Some(on) = confirmed.filter(|_| toggle) {
            let result = match page {
                Page::Channel(ch) => s.set(Control::ChannelEnabled(ch, !on)),
                Page::Logic => s.set(Control::LogicEnabled(!on)),
                _ => { s.usb_channel(!on); s.dirty = true; Ok(()) }
            };
            self.report(result);
        }
        // The native switch has already moved. Show the confirmed state until
        // the next readback acknowledges the command.
        let shown = if page == Page::Usb { Some(inst(cx).usb_gadget.open) } else { confirmed };
        show_input_switch(cx, &self.panel, id, shown);
    }
}

#[cfg(test)]
pub(super) mod render_mode_tests {
    use super::*;
    use makepad_widgets::event::{TouchPoint, TouchUpdateEvent};

    #[test]
    fn a_tap_on_a_closed_tab_only_opens_it_and_the_next_tap_switches_the_input() {
        let (mut cx, mut app) = panels::panel_app();
        inst(&mut cx).set_focus(false);
        app.tick(&mut cx, true);
        let usb = |cx: &mut Cx| inst(cx).usb_gadget.open;
        app.tap_input(&mut cx, Page::Usb);
        assert!(app.settings_page(inst(&mut cx)) == Page::Usb && !usb(&mut cx));
        app.tap_input(&mut cx, Page::Usb);
        assert!(usb(&mut cx));
        app.tap_input(&mut cx, Page::Channel(Channel::Ch2));
        assert!(app.settings_page(inst(&mut cx)) == Page::Channel(Channel::Ch2) && usb(&mut cx));
        // Leaving a page below the tab keeps the input as it is.
        app.open_channel_page(&mut cx, ChannelPage::Measurements);
        assert!(!app.tap_input_tab(&mut cx, Page::Channel(Channel::Ch2)));
        assert!(app.channel_page == ChannelPage::Main);
        assert!(app.tap_input_tab(&mut cx, Page::Channel(Channel::Ch2)));
        app.tap_input(&mut cx, Page::Usb);
        assert!(usb(&mut cx));
        app.tap_input(&mut cx, Page::Usb);
        assert!(!usb(&mut cx));
    }

    /// One quick touch, as the window delivers it.
    pub(crate) fn tap(cx: &mut Cx, app: &mut App, start: f64, at: Vec2d) {
        for (state, time) in [(TouchState::Start, start), (TouchState::Stop, start + 0.05)] {
            let point = TouchPoint { state, abs: at, time, uid: 7, rotation_angle: 0., force: 1., radius: dvec2(1., 1.),
                handled: Default::default(), sweep_lock: Default::default() };
            let event = Event::TouchUpdate(TouchUpdateEvent { time, window_id: CxWindowPool::id_zero(), modifiers: Default::default(), touches: vec![point.clone()] });
            let panel = app.panel.clone();
            let actions = cx.capture_actions(|cx| panel.handle_event(cx, &event, &mut Scope::empty()));
            cx.fingers.process_touch_update_end(&[point]);
            app.handle_actions(cx, &actions);
        }
    }

    #[test]
    fn a_double_tap_on_every_pane_opens_settings_and_no_button_lies_over_the_scope() {
        let on = |channels: [bool; 4]| Arc::new(Snapshot {
            channel_enabled: Some(channels), active_channel: Some(Channel::Ch1), setup: Default::default(),
            frames: Default::default(), frame: None, trigger: None, ethernet_ip: None, status: "Connected".into(),
        });
        for case in ["empty", "analog", "logic", "usb", "meter"] {
            let (mut cx, mut app) = panels::panel_app();
            let mut frame = panels::test_frame(&mut cx);
            let s = inst(&mut cx);
            if case != "empty" { s.accept_snapshot(on([true, true, false, false])); }
            if case == "usb" { s.usb_channel(true); }
            app.load_visible_panels(&mut cx);
            app.tick(&mut cx, true);
            let pane = match case {
                "logic" => { app.mount_logic_pane(&mut cx); app.panel.widget(&cx, ids!(logic_pane)).set_visible(&mut cx, true); ids!(logic_pane) }
                "meter" => {
                    cx.with_vm(App::register_panels);
                    app.mount(&mut cx, panels::METER);
                    app.panel.widget(&cx, ids!(meter_panel)).set_visible(&mut cx, true);
                    ids!(meter_panel)
                }
                "usb" => ids!(usb_gadget_workspace),
                _ => ids!(scope_panel),
            };
            frame(&mut cx, &app.panel);
            assert!(!app.panel.widget(&cx, ids!(controls_toggle)).visible(), "{case}");
            let r = app.panel.widget(&cx, pane).area().rect(&cx);
            assert!(r.size.x > 100. && r.size.y > 100., "{case} {r:?}");
            // The USB bar's title; the middle of any other pane.
            let at = if case == "usb" { app.panel.widget(&cx, ids!(usb_status)).area().rect(&cx).center() } else { r.center() };
            tap(&mut cx, &mut app, 10., at);
            assert!(inst(&mut cx).focus, "{case}: one tap");
            tap(&mut cx, &mut app, 10.2, at + dvec2(12., -9.));
            assert!(!inst(&mut cx).focus, "{case}: two taps");
            app.tick(&mut cx, true);
            assert!(!app.panel.widget(&cx, ids!(controls_toggle)).visible(), "{case}");
        }
    }

    #[test]
    fn two_taps_on_a_usb_control_stay_with_the_device() {
        let (mut cx, mut app) = panels::panel_app();
        let mut frame = panels::test_frame(&mut cx);
        inst(&mut cx).usb_channel(true);
        app.load_visible_panels(&mut cx);
        app.tick(&mut cx, true);
        frame(&mut cx, &app.panel);
        let at = app.panel.widget(&cx, ids!(usb_deck)).area().rect(&cx).center();
        assert!(app.on_usb_control(&mut cx, at));
        for start in [10., 10.2] { tap(&mut cx, &mut app, start, at); }
        assert!(inst(&mut cx).focus);
    }

    #[test]
    fn touch_lock_cancels_pending_tap_and_scale_push_opens_active_input() {
        let mut state = Instrument::default();
        state.plot_tap(1., dvec2(100.0, 50.0));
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
    fn taps_keep_numbers_fixed_and_only_two_quick_taps_on_one_spot_open_settings() {
        for visible in [true, false] {
            let mut s = Instrument { overlays_visible: visible, ..Default::default() };
            let pos = dvec2(84., 64.);
            s.plot_tap(1., pos);
            s.plot_tap(1.08, pos + dvec2(60., 0.));
            assert!(s.focus);
            s.plot_tap(2., pos);
            assert!(s.focus);
            s.plot_tap(2.12, pos);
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
