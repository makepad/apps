use super::{panel_state::PanelCmd, *};

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        // While it asks about the defaults the panel takes nothing but the answer.
        let asking = self.has_reset_confirm && cx.get_global::<Instrument>().confirm_default;
        for action in actions {
            if let Some(cmd) = action.downcast_ref() { self.safe_mode.command(cx, &self.ui, cmd); }
            else if let Some(cmd) = action.downcast_ref::<PanelCmd>() {
                if !asking || matches!(cmd, PanelCmd::Restore(_) | PanelCmd::Close) { self.panel_command(cx, cmd); }
            }
            else if self.window_command(cx, action) || asking { continue; }
            else if let Some(cmd) = action.downcast_ref() { self.view_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.scope_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.trigger_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.path_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.generator_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.statistics_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.appearance_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.bus_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.raw_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.search_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.replay_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.response_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.component_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.audio_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.usb_command(cx, cmd); }
            else if let Some(cmd) = action.downcast_ref() { self.network_command(cx, cmd); }
        }
        let s = cx.get_global::<Instrument>();
        if asking || s.usb_gadget.open || s.audio.open || self.handle_raw_stage(cx, actions) { return; }
        let dismiss = self.has_settings_modal && self.panel.view(cx, ids!(settings_scrim)).finger_up(actions)
            .is_some_and(|up| up.is_primary_hit() && up.was_tap() && !up.cancelled
                && !self.panel.widget(cx, ids!(settings_sheet)).area().rect(cx).contains(up.abs));
        if dismiss {
            cx.get_global::<Instrument>().set_focus(true);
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
    }
}

impl App {
    /// The data log has a window of its own, which no question on the panel holds up.
    #[cfg(target_os = "macos")]
    fn window_command(&mut self, cx: &mut Cx, action: &Action) -> bool {
        action.downcast_ref().is_some_and(|cmd| { self.logger.command(cx, &self.ui, cmd); true })
    }
    #[cfg(not(target_os = "macos"))]
    fn window_command(&mut self, _cx: &mut Cx, _action: &Action) -> bool { false }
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
        assert_eq!(RenderMode::ALL.map(RenderMode::name),
            ["trace", "phosphor", "waterfall", "surface", "spectrum", "spectrum_scroll", "spectrum_flyout", "xy", "multimeter"]);
        for mode in RenderMode::ALL {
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
