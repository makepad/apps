use super::*;

impl App {
    pub(super) fn tick_logic(&mut self, cx: &mut Cx, logic_page: bool, menu_open: bool, force: bool) {
        let instrument = cx.get_global::<Instrument>();
        let Some(capture) = &instrument.capture else { return; };
        let family=instrument.snapshot.as_ref().and_then(|s|s.setup.trigger_family.family);
        let family_controls = !crate::trigger_qualifier::family_query(family).is_empty();
        capture.watch_generator((!instrument.focus && instrument.generator_open) || stream::generator_requested());
        capture.watch_trigger_path((!instrument.focus && instrument.trigger_menu && (instrument.trigger_path_open || family_controls)) || stream::trigger_path_requested());
        let logic = capture.logic();
        // A passive state read discovers front-panel/external changes. Full blocks are
        // read for the digital UI, an active digital log, or a subscribed stream viewer.
        capture.watch_logic(self.has_logic_pane || menu_open || instrument.bus_log_watch || stream::logic_requested());
        let enabled = instrument.snapshot.as_ref().and_then(|s| s.channel_enabled).unwrap_or([false;4]);
        // Each enabled input keeps a timed FFT history, even when another view is visible.
        // Uniform display records already supply it; capture adds RAW pages only for envelopes.
        let analysis_mask = enabled.iter().enumerate().fold(0u8, |mask, (i, &on)| mask | (u8::from(on) << i));
        let fixture_mask = if instrument.grid_meter_inputs_needed() || instrument.fixture.open && instrument.fixture.voltage_input.is_none() { 0b11 } else { 0 };
        capture.watch_phase(if stream::phase_requested() { 0x0f } else { analysis_mask | fixture_mask });
        if !instrument.viewer { stream::publish_logic(logic.clone()); }
        if instrument.panel_render_held { return; }
        let stamp = (logic.enabled, logic.probe, logic.lines, logic.trace.as_ref().map(|r| r.hardware_frames));
        if force || Some(stamp) != self.logic_view_stamp {
            let was = self.logic_view_stamp.replace(stamp).map(|last| last.0);
            instrument.dirty |= was.is_some_and(|was| was != logic.enabled);
            // The input switch also enables logic directly, without opening its tab.
            if logic.enabled == Some(true) && was == Some(Some(false)) { self.mount_logic_pane(cx); }
            if self.has_logic_pane { self.panel.widget(cx, ids!(logic_plot)).redraw(cx); }
        }
        if logic_page && menu_open {
            let now = self.logic_state(&logic);
            cx.publish_state(now);
        }
    }

    /// Passes the scope's stream in from the web page that hosts this viewer, and this
    /// viewer's requests and controls out.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn serve_host_page(&mut self, cx: &mut Cx, event: &Event) {
        const LINES: u32 = 2;
        let Some(capture) = &cx.get_global::<Instrument>().capture else { return };
        if let Event::WebHostBytes(message) = event { capture.host_bytes(message.channel, &message.bytes); }
        if let Some(lines) = capture.host_lines() { cx.send_web_host_bytes(LINES, lines); }
    }

    pub(super) fn tick_screenshot(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut cx.get_global::<Instrument>().save_picture) && self.pending_picture.is_none() {
            match capture_directory("Pictures").and_then(|dir| std::fs::create_dir_all(&dir).map(|()| dir)) {
                Ok(directory) => {
                    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
                    let path = directory.join(format!("capture-{millis}.png"));
                    let id = cx.capture_next_frame_to_file(path.clone());
                    self.pending_picture = Some((id, path, Instant::now()));
                }
                Err(e) => self.last_error = Some((Instant::now(), format!("Save screenshot: {e}"))),
            }
        }
        if let Some((id, path, start)) = &self.pending_picture {
            if path.metadata().is_ok_and(|m| m.len() > 0) {
                self.last_error = Some((Instant::now(), format!("Saved {}", path.display())));
                self.pending_picture = None;
            } else if start.elapsed().as_secs() >= 12 {
                cx.cancel_frame_capture(*id);
                self.last_error = Some((Instant::now(), "Screenshot did not complete".into()));
                self.pending_picture = None;
            }
        }
    }

    pub(super) fn start(&mut self, cx: &mut Cx) {
        self.controls_hint_until = Some(Instant::now() + Duration::from_secs(3));
        let mut state = Instrument::default();
        state.theme=display_appearance::Theme::load();
        state.overlays_visible = display_appearance::load_numbers();
        state.show_fps = display_appearance::load_show_fps();
        state.hdmi_mode = display_appearance::HdmiOutputMode::load();
        #[cfg(all(target_os = "linux", target_arch = "aarch64", not(makepad_os)))]
        if std::env::var_os("MAKEPAD_DSO_PANEL").is_some() {
            if let Err(e) = makepad_widgets::makepad_platform::makepad_hal::backend::linux::direct::offer_output_lease(
                "HDMI-A-1", 1701, "makepad-rigol-hdmi",
            ) { eprintln!("DSO secondary display: {e}"); }
        }
        let lane = std::env::var_os("MAKEPAD_TEST_LANE").is_some_and(|lane| !lane.is_empty());
        let options = connection::Connection::parse(std::env::args().skip(1), std::env::var("MAKEPAD_DSO_ADDR").ok(), lane);
        match options.and_then(|c| {
            state.viewer = c.is_viewer();
            c.start()
        }) {
            Ok(capture) => {
                state.snapshot = Some(capture.latest());
                state.capture = Some(capture);
            }
            Err(reason) => state.startup_error = reason,
        }
        // Only the DSO that reads the instrument has its stream to pass on. One started beside
        // the instrument's own leaves the usual port to it.
        #[cfg(not(target_arch = "wasm32"))]
        match web_remote::port(std::env::args().skip(1), std::env::var("MAKEPAD_DSO_WEB_PORT").ok(), if lane { 0 } else { web_remote::WEB_PORT }) {
            Ok(port) if !state.viewer => web_remote::serve(port),
            Ok(_) => {}
            Err(reason) => state.startup_error = reason,
        }
        cx.set_global(state);
        Self::stock_layout(cx);
        cx.with_vm(|vm| {
            match capture::startup::splash() {
                Ok(Some(source)) if !source.trim().is_empty() => {
                    Self::register_panels(vm);
                    vm.capture_errors();
                    let result = vm.with_instruction_limit(1_000_000, |vm| {
                        vm.eval_transient(ScriptMod::new("", "dso-boot", "startup.splash", 0, 0, &source, &[]))
                    });
                    let errors=vm.take_errors();
                    if !errors.is_empty() { error!("DSO power-on Splash: {}", errors.join("\n")); }
                    else if result.is_err() { error!("DSO power-on Splash: {}", vm.cast_to_string(result)); }
                    else { eprintln!("DSO applied power-on Splash before first draw"); }
                }
                Err(e) => error!("DSO power-on Splash: {}", e),
                _ => {}
            }
        });
        self.next = cx.new_next_frame_app();
    }

    /// The panel as shipped, up at the next tick.
    pub(super) fn stock_layout(cx: &mut Cx) {
        cx.with_vm(|vm| {
            vm.capture_errors();
            vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_panel", "src/instrument.splash", 0, 0, PANEL, &[]));
            for error in vm.take_errors() { error!("DSO panel: {}", error); }
        });
    }

    pub(super) fn bind_panels(&mut self, cx: &mut Cx) {
        self.has_controls_drawer = !self.panel.widget(cx, ids!(controls_drawer)).is_empty();
        self.has_settings_modal = !self.panel.widget(cx, ids!(settings_modal)).is_empty();
        self.has_logic_pane = !self.panel.widget(cx, ids!(logic_plot)).is_empty();
        self.panel.widget(cx, ids!(data_log_open)).set_visible(cx, cfg!(target_os = "macos"));
        self.has_reset_confirm = !self.panel.widget(cx, ids!(reset_confirm)).is_empty();
        self.has_channel_tabs = !self.panel.widget(cx, ids!(tab_ch1)).is_empty();
        self.panel.widget(cx, ids!(desktop_navigation_hint)).set_visible(cx, matches!(cx.os_type(), OsType::Macos | OsType::Windows | OsType::LinuxWindow(_)));
        self.preview_tiles = PREVIEWS.iter().map(|path| self.panel.widget(cx, path)).filter(|w| !w.is_empty()).collect();
        self.preview_layer = self.panel.widget(cx, ids!(preview_layer));
        if let Some(mut layer) = self.preview_layer.borrow_mut::<plot::DsoPreviewLayer>() {
            layer.bind(&self.preview_tiles);
        }
    }

    pub(super) fn swap_layout(&mut self, cx: &mut Cx) {
        if let Some(panel) = cx.get_global::<Instrument>().pending_layout.take() {
            cx.get_global::<Instrument>().network.layout_changed();
            let host = self.ui.widget(cx, ids!(instrument_host));
            if let Some(mut view) = host.borrow_mut::<View>() {
                view.children.clear();
                view.children.push((id!(instrument), panel.clone()));
                cx.widget_tree_mark_dirty(view.widget_uid());
            }
            self.panel = panel;
            // Custom layouts own their whole tree, including minimal readout-only layouts.
            self.custom_layout = !self.panel.widget(cx, ids!(settings_modal)).is_empty()
                || self.panel.widget(cx, ids!(settings_mount)).is_empty();
            self.shown_theme = None;
            self.panel_prewarm = Default::default();
            self.last_panel_frame = None;
            self.bind_panels(cx);
            self.settings_motion = SettingsMotion::default();
            self.settings_overflow = None;
            self.trigger_page = TriggerPage::Main;
            self.shown_audio = None;
            self.shown_usb = None;
            self.settings_swipe = None;
            self.channel_page = ChannelPage::Views;
            if matches!(cx.os_type(), OsType::Macos) {
                self.panel.widget(cx, ids!(mac_lights_space)).set_visible(cx, true);
                let handle = self.panel.widget(cx, ids!(caption_handle));
                let region = (!handle.is_empty()).then(|| (handle, Vec::new()));
                self.ui.window(cx, ids!(main_window)).set_drag_region(cx, region);
            }
            cx.get_global::<Instrument>().dirty = true;
            self.drawn_waveforms = Default::default();
            self.drawn_fps = None;
            self.drawn_channels = None;
            self.drawn_spectrum_result = [None; 4];
            self.ui.redraw(cx);
        }
    }

    pub(super) fn pane_accepts_input(&self, cx: &mut Cx, pos: Vec2d) -> bool {
        if cx.get_global::<Instrument>().raw.source.is_some() { return false; }
        if self.has_settings_modal && (!cx.get_global::<Instrument>().focus || self.settings_motion.amount > 0.0) {
            return false;
        }
        if matches!(cx.os_type(), OsType::Macos) && self.panel.widget(cx, ids!(caption_handle)).area().rect(cx).contains(pos) {
            return false;
        }
        if !cx.get_global::<Instrument>().focus && self.panel.widget(cx, ids!(controls_drawer)).area().rect(cx).contains(pos) {
            return false;
        }
        let key = self.panel.widget(cx, ids!(controls_toggle));
        !key.visible() || !key.area().rect(cx).contains(pos)
    }

    pub(super) fn tick_settings_modal(&mut self, cx: &mut Cx, open: bool) {
        if !self.has_settings_modal { return; }
        let motion = &mut self.settings_motion;
        let was_open = motion.open;
        let was_caching = motion.caches_controls();
        let moved = motion.advance(open, Instant::now());
        if !open && !moved { return; }
        let size = self.ui.window(cx, ids!(main_window)).get_inner_size(cx);
        let resized = size != motion.window_size;
        let transparency = cx.get_global::<Instrument>().appearance.transparency;
        if !moved && !resized && motion.transparency == Some(transparency) { return; }
        let modal = self.panel.view(cx, ids!(settings_modal));
        let flat = self.panel.view(cx, ids!(settings_flat_backdrop));
        let contents = self.panel.view(cx, ids!(settings_contents));
        let caching = motion.caches_controls();
        if caching != was_caching {
            if let Some(mut view) = contents.borrow_mut() {
                if caching { view.set_optimize(cx, view::ViewOptimize::Texture); }
                else {
                    view.set_optimize(cx, view::ViewOptimize::DrawList);
                    discard_settings_cache(cx, &mut view);
                }
                view.redraw_self(cx);
            }
        }
        if !was_open && open {
            modal.set_visible(cx, true);
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                plot.cancel_swipe(cx);
            }
        }
        if !open && motion.amount == 0.0 {
            modal.set_visible(cx, false);
            if !self.custom_layout { self.panel.widget(cx, ids!(scope_scene)).set_visible(cx, true); }
            return;
        }
        motion.transparency = Some(transparency);
        if !self.custom_layout {
            self.panel.widget(cx, ids!(scope_scene)).set_visible(cx, motion.amount < 1.0 || transparency != 0);
        }
        let w = (size.x - if size.x < 560.0 { 12.0 } else { 36.0 }).clamp(1.0, 892.0);
        let h = (size.y - if size.y < 440.0 { 12.0 } else { 44.0 }).clamp(1.0, 560.0);
        if resized {
            motion.window_size = size;
            let shortcuts = self.panel.view(cx, ids!(settings_quickbar));
            if let Some(mut bar) = shortcuts.borrow_mut() {
                (bar.layout.flow, bar.layout.spacing) = if w < 840.0 { (Flow::Down, 4.0) } else { (Flow::right(), 16.0) };
            }
            if let Some(mut row) = self.panel.view(cx, ids!(display_shortcuts)).borrow_mut() {
                row.layout.flow = if w < 380.0 { Flow::Down } else { Flow::right() };
            }
            let split_header = !self.panel.widget(cx, ids!(global_actions)).is_empty();
            if let Some(mut controls) = self.panel.view(cx, ids!(time_controls)).borrow_mut() {
                let stack = w < if split_header { 468.0 } else { 640.0 };
                (controls.layout.flow, controls.layout.spacing) =
                    if stack { (Flow::Down, 2.0) } else { (Flow::right(), 16.0) };
            }
            for (id, min_width) in [(ids!(settings_columns), 690.), (ids!(network_main), 690.), (ids!(replay_columns), 690.),
                (ids!(pair_columns), 500.),
                (ids!(logic_pods), 540.), (ids!(system_setup), 710.), (ids!(generator_waves), 522.)] {
                if let Some(mut body) = self.panel.view(cx, id).borrow_mut() {
                    body.layout.flow = if w < min_width { Flow::Down } else { Flow::right() };
                }
            }
            if self.has_channel_tabs {
                let stacked = w < if split_header { 816.0 } else { 710.0 };
                if let Some(mut tabs) = self.panel.view(cx, ids!(settings_tabs)).borrow_mut() {
                    tabs.layout.flow = if stacked { Flow::Down } else { Flow::right() };
                }
                if let Some(mut tabs) = self.panel.view(cx, ids!(channel_tabs)).borrow_mut() {
                    let pair_rows = w < if split_header { 480.0 } else { 394.0 };
                    tabs.layout.flow = if pair_rows { Flow::Down } else { Flow::right() };
                }
                let height = if !self.panel.widget(cx, ids!(logic_tile)).is_empty() { 52.0 }
                    else if split_header { 48.0 } else { 44.0 };
                let full = Walk { height: Size::Fixed(height), ..Walk::fill() };
                let fixed = Walk::fixed(if split_header { 306.0 } else { 178.0 }, height);
                self.panel.view(cx, ids!(global_tabs)).set_walk(cx, if stacked { full } else { fixed });
                if split_header {
                    let compact = w < 350.0;
                    self.panel.widget(cx, ids!(global_tab_spacer)).set_visible(cx, stacked && !compact);
                    self.panel.view(cx, ids!(global_actions)).set_walk(cx, if compact {
                        Walk { height: Size::Fixed(44.0), ..Walk::fill() }
                    } else { Walk::fixed(184.0, 44.0) });
                }
            }
            self.panel.view(cx, ids!(settings_sheet)).set_walk(cx, Walk::fixed(w, h));
        }
        let phase = [motion.amount as f32];
        if let Some((pass, _)) = contents.borrow().and_then(|v| v.texture_cache_ids()) {
            if cx.passes[pass].debug_name.is_empty() { cx.passes[pass].debug_name.push_str("DSO settings"); }
        }
        flat.set_uniform(cx, id!(sheet_size), &[w as f32, h as f32]);
        flat.set_uniform(cx, id!(phase), &phase);
        // Preserve the opacity control's endpoints and keep the middle readable over bright traces.
        let t = f32::from(transparency) / 100.0;
        flat.set_uniform(cx, id!(opaque), &[1.0 - t * t]);
        contents.set_uniform(cx, id!(phase), &phase);
        if flat.is_empty() { self.panel.view(cx, ids!(settings_scrim)).set_uniform(cx, id!(phase), &phase); }
        // The resized sheet already invalidated its children in set_walk.
        if let Some(view) = modal.borrow() {
            view.redraw_self(cx);
        };
    }

    pub(super) fn sync_display_lease(&mut self, cx: &mut Cx) {
        // Boot health requires one physical presentation even if the owner
        // reconnected while the DSO was restarting.
        let requested = display_lease::requested();
        #[cfg(all(target_os = "linux", not(makepad_os)))]
        if requested && !self.panel_has_scanout {
            self.panel_has_scanout = cx.linux_display_snapshot().outputs.iter()
                .any(|output| output.name == "card0-DSI-1" && output.active);
        }
        let held = requested && self.panel_has_scanout;
        #[cfg(all(target_os = "linux", not(makepad_os)))]
        let held = {
            let view = cx.get_global::<Instrument>();
            let share = view.viewer && view.screen_sync_enabled && view.focus && !view.network.open
                && !view.replay.open && !view.fixture.open && !view.audio.open && !view.usb_gadget.open
                && self.settings_motion.amount == 0.0 && !self.theme_palette_open;
            held || (view.viewer && worker_display::held(share))
        };
        if held == cx.get_global::<Instrument>().panel_render_held { return; }
        let state = cx.get_global::<Instrument>();
        state.panel_render_held = held;
        state.presentation_sample = None;
        state.display_fps = 0.;
        state.dirty = true;
        if held {
            self.display_service_timer = cx.start_interval(1. / 60.);
        } else {
            cx.stop_timer(std::mem::take(&mut self.display_service_timer));
            self.next = cx.new_next_frame_app();
            self.last_labels = None;
        }
    }

    pub(super) fn service_held_display(&mut self, cx: &mut Cx) {
        // Acknowledge after the previous beat has finished recording and the
        // backend has retired every outstanding submission. No draw is needed.
        if display_lease::awaiting_ack() && cx.frame_completion_serial() >= cx.frame_submission_serial() {
            display_lease::ready();
        }
        self.sync_screen(cx);
        let state = cx.get_global::<Instrument>();
        state.finish_download();
        state.finish_event_work();
        state.dirty |= state.fra.poll();
        state.dirty |= state.bus.drain();
        if let Some(capture) = &state.capture { state.accept_snapshot(capture.latest()); }
        stream::publish(state.snapshot.as_deref());
        if state.audio.open {
            let frames = state.channel_frames();
            let pool = cx.task_pool();
            let audio = &mut cx.get_global::<Instrument>().audio;
            audio.worker.poll(&pool, &frames, audio.reference);
        }
        self.tick_fixture(cx);
        self.tick_grid_meters(cx);
        self.tick_replay(cx);
        self.tick_network(cx);
        let menu_open = !cx.get_global::<Instrument>().focus;
        self.tick_logic(cx, false, menu_open, false);
    }

    pub(super) fn tick(&mut self, cx: &mut Cx, force: bool) {
        if cx.get_global::<Instrument>().focus { self.theme_palette_open = false; }
        self.sync_screen(cx);
        self.tick_network(cx);
        if force || cx.get_global::<Instrument>().dirty { self.load_visible_panels(cx); }
        self.sync_theme(cx);
        if self.has_settings_modal && !cx.get_global::<Instrument>().focus { self.sync_settings_overflow(cx); }
        cx.get_global::<Instrument>().finish_download();
        cx.get_global::<Instrument>().finish_event_work();
        if let Some(capture) = &cx.get_global::<Instrument>().capture { capture.step_spectra(); }
        let state=cx.get_global::<Instrument>(); state.dirty |= state.fra.poll();
        #[cfg(target_os = "macos")]
        self.logger.tick(cx, &self.ui, &self.panel);
        self.tick_screenshot(cx);
        if self.tick_usb_gadget(cx) || self.tick_audio(cx) { return; }
        let state = cx.get_global::<Instrument>();
        if std::mem::take(&mut state.needs_display_clear) {
            for widget in std::iter::once(self.panel.widget(cx, ids!(plot))).chain(self.preview_tiles.iter().cloned()) {
                if let Some(mut plot) = widget.borrow_mut::<plot::DsoPlot>() {
                    for ch in CHANNELS { plot.clear_channel(ch.index()); }
                }
                widget.redraw(cx);
            }
        }
        let has_meter_workspace = cx.get_global::<Instrument>().fixture.open && !self.panel.widget(cx, ids!(fixture_workspace)).is_empty();
        let state = cx.get_global::<Instrument>();
        let open = !state.focus && !(has_meter_workspace && state.fixture.open);
        self.tick_settings_modal(cx, open);
        let state = cx.get_global::<Instrument>();
        state.update_display_fps();
        state.dirty |= state.bus.drain();
        let display_fps = state.display_fps;
        if let Some(capture) = state.capture.as_ref() { state.accept_snapshot(capture.latest()); }
        self.tick_fixture(cx);
        self.tick_grid_meters(cx);
        self.tick_replay(cx);
        let plot_widget = self.panel.widget(cx, ids!(plot));
        let (native_plot, moving) = plot_widget.borrow_mut::<plot::DsoPlot>()
            .map_or((false, false), |mut plot| (true, plot.tick_swipe(cx)));
        let state = cx.get_global::<Instrument>();
        let edit = self.edited_channel(state);
        if self.channel_page == ChannelPage::Statistics { state.start_statistics(edit); }
        let active_channel = state.active_channel();
        let confirmed_enabled = state.snapshot.as_ref().and_then(|s| s.channel_enabled);
        let enabled = confirmed_enabled.unwrap_or([false; 4]);
        let channels_changed = self.drawn_channels != Some((confirmed_enabled, active_channel));
        let frames = state.plot_frames();
        let enabled_mask = enabled.iter().enumerate().fold(0u8, |mask, (i, &on)| mask | (u8::from(on) << i));
        let pane_presets = CHANNELS.map(|ch| {
            let primary = state.pane_primary(state.group_mask(ch) & enabled_mask);
            state.preset(CHANNELS[primary])
        });
        let sliding = state.screen_slide.filter(|slide| slide.position != 0);
        let mut comparison_stamp = [None; 4];
        for (i, pane) in pane_presets.iter().enumerate() {
            let incoming = sliding.filter(|slide| state.group_mask(CHANNELS[i]) & (1 << slide.channel) != 0)
                .map(|slide| state.preset(CHANNELS[usize::from(slide.channel)]).step(if slide.position < 0 { 1 } else { -1 }));
            let visible = enabled[i] && [Some(*pane), incoming].into_iter().flatten()
                .any(|preset| matches!(preset, Preset::Wave(mode) if mode.is_spectrum()));
            let demand = if visible && state.history_record().is_none() { state.fft_comparison[i] } else { spectrum::CompareMode::Live };
            if self.compare_demand[i] != demand {
                if let Some(capture) = &state.capture {
                    capture.spectrum_for(CHANNELS[i]).request_comparison(demand);
                    self.compare_demand[i] = demand;
                }
            }
            if visible && demand != spectrum::CompareMode::Live {
                comparison_stamp[i] = frames[i].as_deref().and_then(|f| state.spectrum_for(f))
                    .and_then(|scan| state.comparison_for(&scan)).map(|c| (c.epoch,c.result_id,c.mode));
            }
        }
        let spectrum_result = std::array::from_fn(|i| {
            if matches!(pane_presets[i], Preset::Wave(m) if m.is_spectrum()) {
                state.spectrum_for(frames[i].as_deref()?).map(|s| s.result_id)
            } else { None }
        });
        let waveform = std::array::from_fn(|i| frames[i].as_ref().map(|f| WaveformView::of(f, match pane_presets[i] {
            Preset::Wave(mode) => mode, Preset::Meter => RenderMode::Trace,
        })));
        let now = Instant::now();
        let scroll_meter = (0..4).any(|i| enabled[i] && pane_presets[i] == Preset::Meter && state.meter_history[i].scrolling(now));
        let empty_status = if state.frame().is_none() { state.status() } else { "" };
        let empty_status_changed = self.drawn_empty_status != empty_status;
        if empty_status_changed {
            self.drawn_empty_status.clear();
            self.drawn_empty_status.push_str(empty_status);
        }
        if !state.viewer { stream::publish(state.snapshot.as_deref()); }
        let meter = state.meter() && !native_plot && enabled.iter().filter(|v| **v).count() <= 1;
        let focus = state.focus;
        let touch_locked = state.touch_locked;
        let (tab, page) = self.settings_page(state);
        let system_page = tab == "system";
        let confirming = state.confirm_default && !focus && self.has_reset_confirm;
        let fra_open=state.fra.open;let fixture_open=state.fixture.open;
        let full_meter = has_meter_workspace && fixture_open;
        let fps_visible = state.show_fps && focus && !full_meter && state.raw.source.is_none();
        let replay_open = state.replay.open;
        let network_open=state.network.open;
        let options = state.snapshot.as_ref().map_or_else(Default::default, |s| s.setup.options[edit.index()]);
        let options_changed = self.shown_options != Some((edit, options));
        self.shown_options = Some((edit, options));
        let dirty = std::mem::take(&mut state.dirty) || force || channels_changed || options_changed;
        let hide_hint = self.controls_hint_until.is_some_and(|until| Instant::now() >= until);
        if hide_hint { self.controls_hint_until = None; }
        if dirty {
            let trace_colors = state.trace_colors;
            let voltage = full_meter && state.fixture.voltage_input.is_some();
            if self.last_touch_lock != touch_locked {
                self.last_touch_lock = touch_locked;
                self.cancel_raw_contact(cx);
                self.settings_swipe = None;
                self.unlock_contact = None;
                if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() { plot.cancel_swipe(cx); }
            }
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                plot.set_trace_colors(trace_colors);
                for i in 0..4 {
                    if !enabled[i] || frames[i].is_none() || meter {
                        plot.clear_channel(i);
                    }
                }
            }
            // Invalidate recorded lists once, without walking every control
            // on hidden Settings pages just to request the same draw.
            if !self.custom_layout && self.has_settings_modal && !self.panel.area().is_empty() {
                cx.redraw_area_and_children(self.panel.area());
            } else {
                self.panel.redraw(cx);
            }
            self.sync_raw_controls(cx);
            for (id, visible) in [
                (ids!(fixture_workspace), full_meter), (ids!(instrument_workspace), !full_meter),
                (ids!(fixture_panel), full_meter || system_page && fixture_open && !confirming), (ids!(fixture_history), voltage),
                (ids!(bus_panel), self.settings_bus), (ids!(network_panel), system_page && network_open && !confirming),
                (ids!(replay_panel), system_page && replay_open && !confirming), (ids!(fra_panel), system_page && fra_open && !confirming),
            ] { self.panel.widget(cx, id).set_visible(cx, visible); }
            if (!focus || self.custom_layout) && !full_meter {
                self.sync_appearance(cx);
                let now = self.view_state(cx.get_global::<Instrument>());
                cx.publish_state(now);
            }
        }
        self.drawn_channels = Some((confirmed_enabled, active_channel));
        // Repeated reads of one acquisition add nothing to either history.
        // Time-dependent shaders keep animating with the cached draw list.
        let samples_changed = waveform != self.drawn_waveforms || spectrum_result != self.drawn_spectrum_result;
        let covered = !self.custom_layout && self.has_settings_modal && self.settings_motion.amount == 1.0 && self.settings_motion.transparency == Some(0);
        let shown_fps = self.drawn_fps;
        if moving || scroll_meter || channels_changed || samples_changed || comparison_stamp != self.drawn_comparison || dirty || empty_status_changed {
            if !meter && !full_meter && !covered { self.panel.widget(cx, ids!(plot)).redraw(cx); }
            // Refresh the badge only alongside work that already draws the display.
            self.drawn_fps = fps_visible.then(|| display_fps.round() as u32);
            self.drawn_waveforms = waveform;
            self.drawn_spectrum_result = spectrum_result;
            self.drawn_comparison = comparison_stamp;
        }
        if dirty || hide_hint || self.drawn_fps != shown_fps {
            let now = self.panel_state(cx.get_global::<Instrument>(), meter, self.drawn_fps);
            cx.publish_state(now);
        }
        let gallery = !self.theme_palette_open && page == "views" && !confirming
            && (!focus || self.settings_motion.amount > 0.0) && !full_meter;
        if let Some(mut layer) = self.preview_layer.borrow_mut::<plot::DsoPreviewLayer>() {
            if layer.sync(cx, gallery, edit, self.settings_motion.amount as f32, dirty || channels_changed) {
                layer.redraw(cx);
            }
        } else if gallery && (dirty || samples_changed) {
            for tile in &self.preview_tiles {
                if let Some(mut p) = tile.borrow_mut::<plot::DsoPlot>() { p.set_preview_channel(edit); }
                tile.redraw(cx);
            }
        }
        self.tick_logic(cx, page == "logic", !focus, dirty || channels_changed);
        if focus && !meter && (self.has_controls_drawer || !self.custom_layout) { return; }
        // Update text independently from the waveform refresh cadence.
        if !(dirty || self.last_labels.is_none_or(|t| t.elapsed() >= Duration::from_millis(150))) { return; }
        self.last_labels = Some(Instant::now());
        let now = self.readout_state(cx.get_global::<Instrument>());
        cx.publish_state(now);
        // A custom layout can show any page's values.
        let shows = |name| self.custom_layout || !focus && page == name;
        if shows("trigger") {
            let now = self.trigger_state(cx.get_global::<Instrument>());
            cx.publish_state(now);
        }
        if shows("generator") {
            let now = self.generator_state(cx.get_global::<Instrument>());
            cx.publish_state(now);
        }
        if shows("measurements") {
            let now = self.timing_state(cx.get_global::<Instrument>());
            cx.publish_state(now);
        }
        if shows("statistics") {
            let s = cx.get_global::<Instrument>();
            let record = Some((edit, s.reading(edit).map(|f| f.hardware_frames)));
            if dirty || record != self.shown_statistics {
                let now = self.statistics_state(s);
                cx.publish_state(now);
                self.shown_statistics = record;
            }
        }
        let panel = &self.panel;
        let shown = |cx: &Cx, path: &[LiveId]| visible_in_panel(cx, panel, &panel.widget(cx, path));
        if page == "logic" && self.settings_bus { self.show_bus(cx); }
        if fixture_open && shown(cx, ids!(fixture_panel)) {
            self.show_fixture(cx);
            if shown(cx, ids!(fixture_history)) { panel.widget(cx, ids!(fixture_trend)).redraw(cx); }
        }
        if fra_open && shown(cx, ids!(fra_panel)) { self.show_fra(cx); }
        if replay_open && shown(cx, ids!(replay_panel)) { self.show_replay(cx); }
        if network_open && (shown(cx, ids!(network_panel)) || shown(cx, ids!(pair_stage))) { self.show_network(cx); }
    }
}

// Readouts can live outside their usual pages in a custom Splash layout.
fn visible_in_panel(cx: &Cx, panel: &WidgetRef, widget: &WidgetRef) -> bool {
    if widget.is_empty() || !widget.visible() || !panel.visible() { return false; }
    let tree = cx.widget_tree();
    let mut uid = widget.widget_uid();
    let root = panel.widget_uid();
    while let Some(parent) = tree.parent_of(uid) {
        if parent == root { break; }
        if !tree.widget(parent).visible() { return false; }
        uid = parent;
    }
    true
}

#[test]
fn settings_reuses_the_first_control_texture_across_plot_and_preview_redraws() {
    let (mut cx, mut app) = panels::panel_app();
    cx.get_global::<Instrument>().set_focus(false);
    app.load_visible_panels(&mut cx);
    let controls = app.panel.view(&cx, ids!(settings_contents));
    assert!(controls.cached_texture_id().is_none());
    app.tick_settings_modal(&mut cx, true);
    // The test host has no window. Give its sheet the stock 1x dimensions.
    app.panel.view(&cx, ids!(settings_sheet)).set_walk(&mut cx, Walk::fixed(892., 556.));
    let mut frame = panels::test_frame(&mut cx);
    frame(&mut cx, &app.panel);
    let (cache, recorded) = controls.borrow().unwrap().texture_cache_ids().unwrap();
    let first = cx.draw_lists[recorded].redraw_id;
    let rect = Rect { pos: dvec2(66., 22.), size: dvec2(892., 556.) };
    assert_eq!(cx.get_pass_rect(cache, 1.), Some(rect));

    // Only the waveforms, previews and sheet opacity change.
    cx.new_draw_event = Default::default();
    cx.passes[cache].paint_dirty = false;
    app.settings_motion.started = Some(Instant::now() - Duration::from_secs(1));
    app.tick_settings_modal(&mut cx, true);
    app.panel.widget(&cx, ids!(plot)).redraw(&mut cx);
    app.preview_layer.redraw(&mut cx);
    frame(&mut cx, &app.panel);
    assert_eq!(cx.draw_lists[recorded].redraw_id, first);
    assert!(!cx.passes[cache].paint_dirty);
    assert_eq!(cx.get_pass_rect(cache, 1.), Some(rect));

    cx.new_draw_event = Default::default();
    app.tick_settings_modal(&mut cx, true);
    assert!(!cx.new_draw_event.will_redraw());
    let now = app.readout_state(cx.get_global::<Instrument>());
    cx.publish_state(now);
    panels::end_turn(&mut cx);
    assert_eq!(app.panel.widget(&cx, ids!(ethernet_ip)).text(), "Unavailable");
    frame(&mut cx, &app.panel);
    assert_ne!(cx.draw_lists[recorded].redraw_id, first);
    assert!(cx.passes[cache].paint_dirty);
}
