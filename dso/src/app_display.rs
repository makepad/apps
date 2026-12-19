use super::*;

const PANEL_MOUNTS: [(&[LiveId], LiveId, LiveId); 7] = [
    (ids!(scope_scene), id!(logic_mount), id!(logic_pane)),
    (ids!(instrument_workspace), id!(meter_mount), id!(meter_panel)),
    (ids!(instrument_workspace), id!(raw_mount), id!(raw_workspace)),
    (ids!(instrument_workspace), id!(settings_mount), id!(settings_modal)),
    (&[], id!(fixture_mount), id!(fixture_workspace)),
    (&[], id!(usb_mount), id!(usb_gadget_workspace)),
    (&[], id!(audio_mount), id!(audio_workspace)),
];

impl App {
    pub(super) fn handle_logic_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let Some(logic) = cx.get_global::<Instrument>().capture.as_ref().map(|c| c.logic()) else { return; };
        let mut command = None;
        for (n, id) in LOGIC_LINES.into_iter().enumerate() {
            if self.panel.button(cx, id).clicked(actions) {
                command = Some(Control::LogicLine(n as u8, logic.lines & (1 << n) == 0));
            }
        }
        if let Some(thresholds) = logic.thresholds {
            for (id, pod, step) in [(ids!(logic_p1_less), 0,-0.1), (ids!(logic_p1_more),0,0.1),
                (ids!(logic_p2_less),1,-0.1), (ids!(logic_p2_more),1,0.1)] {
                if self.panel.button(cx,id).clicked(actions) {
                    let value = ((thresholds[pod] + step) * 10.).round() / 10.;
                    command = Some(Control::LogicThreshold(pod as u8 + 1, value.clamp(-15.,15.)));
                }
            }
        }
        if let Some(c) = command {
            if let Err(err) = cx.get_global::<Instrument>().set(c) { self.last_error = Some((Instant::now(), err)); }
        }
    }

    pub(super) fn tick_logic(&mut self, cx: &mut Cx, logic_page: bool, menu_open: bool, any_analog: bool, force: bool) {
        let instrument = cx.get_global::<Instrument>();
        let Some(capture) = &instrument.capture else {
            if menu_open && force { show_input_switch(cx, &self.panel, ids!(enable_logic), None); }
            return;
        };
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
            self.logic_view_stamp = Some(stamp);
            let on = logic.enabled == Some(true);
            if self.has_logic_pane {
                self.panel.widget(cx, ids!(logic_pane)).set_visible(cx, on);
                self.panel.widget(cx, ids!(scope_panel)).set_visible(cx, any_analog || !on);
                self.panel.widget(cx, ids!(logic_plot)).redraw(cx);
            }
            if menu_open {
                show_input_switch(cx, &self.panel, ids!(enable_logic), logic.enabled);
                if logic_page {
                    for (line,id) in LOGIC_LINES.into_iter().enumerate() {
                        highlight_button(cx,&self.panel,id,logic.lines & (1<<line) != 0);
                    }
                }
            }
        }
        if logic_page && menu_open && (force || self.last_labels.is_none_or(|t| t.elapsed() >= Duration::from_millis(150))) {
            self.panel.label(cx,ids!(logic_status)).set_text(cx,&logic.status);
            let detail = match (logic.probe, &logic.trace) {
                (Some(false), _) => "Connect the digital probe to the LA port".into(),
                (_, Some(r)) => format!("{} samples   ·   {}/sample",r.words.len(),seconds(r.x_increment,3)),
                (Some(true), None) => "Probe connected".into(),
                _ => "Probe detection unavailable".into(),
            };
            self.panel.label(cx,ids!(logic_record)).set_text(cx,&detail);
            for (pod,id) in [ids!(logic_threshold1),ids!(logic_threshold2)].into_iter().enumerate() {
                let level = logic.thresholds.map_or_else(|| "—".into(), |v| volts(v[pod],2));
                let group = if pod == 0 { "D0–D7" } else { "D8–D15" };
                self.panel.label(cx,id).set_text(cx,&format!("{group}   {level}"));
            }
        }
    }

    pub(super) fn tick_screenshot(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut cx.get_global::<Instrument>().save_picture) && self.pending_picture.is_none() {
            let directory = capture_directory("Pictures");
            match std::fs::create_dir_all(&directory) {
                Ok(()) => {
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
        let options = connection::Connection::parse(std::env::args().skip(1), std::env::var("MAKEPAD_DSO_ADDR").ok());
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
        cx.set_global(state);
        cx.with_vm(|vm| {
            vm.capture_errors();
            vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_panel", "src/instrument.splash", 0, 0, PANEL, &[]));
            for error in vm.take_errors() { error!("DSO panel: {}", error); }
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
        self.next = cx.new_next_frame();
    }

    fn register_panels(vm: &mut ScriptVm) {
        let dso = vm.module(id!(dso));
        if vm.value(dso, id!(panels)).is_object() { return; }
        vm.capture_errors();
        logic_plot::script_mod(vm);
        bus_timeline::script_mod(vm);
        audio_plot::script_mod(vm);
        usb_gadget_widgets::script_mod(vm);
        replay_plot::script_mod(vm);
        qr_widget::script_mod(vm);
        vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_usb", "src/usb_gadget.splash", 0, 0, include_str!("usb_gadget.splash"), &[]));
        vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_audio", "src/audio.splash", 0, 0, include_str!("audio.splash"), &[]));
        vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_panels", "src/instrument_panels.splash", 0, 0, include_str!("instrument_panels.splash"), &[]));
        for error in vm.take_errors() { error!("DSO panels: {}", error); }
    }

    pub(super) fn load_visible_panels(&mut self, cx: &mut Cx) {
        let state = cx.get_global::<Instrument>();
        if !state.focus || state.raw.source.is_some() || state.fixture.open || makepad_platform::first_present_seen() {
            self.ensure_panels_loaded(cx);
        }
    }

    pub(super) fn ensure_panels_loaded(&mut self, cx: &mut Cx) {
        if self.panels_loaded || self.panel.is_empty() { return; }
        // Replace slots in place to preserve overlay order and the logic pane's Fill weight.
        let mounted = cx.with_vm(|vm| {
            Self::register_panels(vm);
            let dso = vm.module(id!(dso));
            let Some(panels) = vm.value(dso, id!(panels)).as_object() else { return false; };
            for (parent, slot, name) in PANEL_MOUNTS {
                let host = if parent.is_empty() { self.panel.clone() } else { self.panel.widget(vm.cx_mut(), parent) };
                let Some(mut view) = host.borrow_mut::<View>() else { continue; };
                let Some(child) = view.children.iter_mut().find(|(id, _)| *id == slot) else { continue; };
                let value = vm.value(panels, name);
                let widget = WidgetRef::script_from_value(vm, value);
                if widget.is_empty() { error!("DSO missing panel: {:?}", name); return false; }
                *child = (name, widget);
                vm.cx_mut().widget_tree_mark_dirty(view.widget_uid());
            }
            true
        });
        if !mounted { return; }
        self.panels_loaded = true;
        self.bind_panels(cx);
        cx.get_global::<Instrument>().dirty = true;
        self.panel.redraw(cx);
    }

    fn bind_panels(&mut self, cx: &mut Cx) {
        self.shown_theme=None;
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
            let replacing = !self.panel.is_empty();
            self.panel = panel;
            // Custom layouts own their whole tree, including minimal readout-only layouts.
            self.panels_loaded = !self.panel.widget(cx, ids!(settings_modal)).is_empty()
                || self.panel.widget(cx, ids!(settings_mount)).is_empty();
            if self.panels_loaded {
                self.bind_panels(cx);
            } else if replacing {
                self.ensure_panels_loaded(cx);
            }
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
        let moved = motion.advance(open, Instant::now());
        if !open && !moved { return; }
        let modal = self.panel.view(cx, ids!(settings_modal));
        let flat = self.panel.view(cx, ids!(settings_flat_backdrop));
        let transparency = cx.get_global::<Instrument>().appearance.transparency;
        let contents = self.panel.view(cx, ids!(settings_contents));
        let fading = motion.started.is_some();
        if fading != motion.caching_controls {
            motion.caching_controls = fading;
            if let Some(mut view) = contents.borrow_mut() {
                if fading { view.set_optimize(cx, view::ViewOptimize::Texture); }
                else {
                    view.set_optimize(cx, view::ViewOptimize::DrawList);
                    discard_settings_cache(cx, &mut view);
                }
                view.redraw(cx);
            }
        }
        if was_open != open && open {
            modal.set_visible(cx, true);
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                plot.cancel_swipe(cx);
            }
        }
        if !open && motion.amount == 0.0 {
            modal.set_visible(cx, false);
            return;
        }
        let size = self.ui.window(cx, ids!(main_window)).get_inner_size(cx);
        let resized = size != motion.window_size;
        if !moved && !resized && motion.transparency == Some(transparency) { return; }
        motion.transparency = Some(transparency);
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
                (ids!(logic_pods), 540.), (ids!(system_setup), 710.)] {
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
            if cx.passes[pass].debug_name.is_empty() { cx.passes[pass].debug_name.push_str("DSO settings fade"); }
        }
        flat.set_uniform(cx, id!(sheet_size), &[w as f32, h as f32]);
        flat.set_uniform(cx, id!(phase), &phase);
        // Preserve the opacity control's endpoints and keep the middle readable over bright traces.
        let t = f32::from(transparency) / 100.0;
        flat.set_uniform(cx, id!(opaque), &[1.0 - t * t]);
        contents.set_uniform(cx, id!(phase), &phase);
        if flat.is_empty() { self.panel.view(cx, ids!(settings_scrim)).set_uniform(cx, id!(phase), &phase); }
        modal.redraw(cx);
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
            self.next = cx.new_next_frame();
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
        self.tick_logic(cx, false, menu_open, false, false);
    }

    pub(super) fn tick(&mut self, cx: &mut Cx, force: bool) {
        if cx.get_global::<Instrument>().focus { self.theme_palette_open = false; }
        self.sync_screen(cx);
        if !self.panels_loaded { self.load_visible_panels(cx); }
        self.sync_theme(cx);
        if self.panels_loaded { self.sync_settings_overflow(cx); }
        cx.get_global::<Instrument>().finish_download();
        cx.get_global::<Instrument>().finish_event_work();
        let state=cx.get_global::<Instrument>(); state.dirty |= state.fra.poll();
        #[cfg(target_os = "macos")]
        self.logger.tick(cx, &self.ui, &self.panel);
        self.tick_screenshot(cx);
        if self.panels_loaded && (self.tick_usb_gadget(cx) || self.tick_audio(cx)) { return; }
        let state = cx.get_global::<Instrument>();
        if std::mem::take(&mut state.needs_display_clear) {
            for widget in std::iter::once(self.panel.widget(cx, ids!(plot))).chain(self.preview_tiles.iter().cloned()) {
                if let Some(mut plot) = widget.borrow_mut::<plot::DsoPlot>() {
                    for ch in CHANNELS { plot.clear_channel(ch.index()); }
                }
                widget.redraw(cx);
            }
        }
        let has_meter_workspace = self.panels_loaded && !self.panel.widget(cx, ids!(fixture_workspace)).is_empty();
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
        if self.panels_loaded { self.tick_network(cx); }
        let plot_widget = self.panel.widget(cx, ids!(plot));
        let (native_plot, moving) = plot_widget.borrow_mut::<plot::DsoPlot>()
            .map_or((false, false), |mut plot| (true, plot.tick_swipe(cx)));
        let state = cx.get_global::<Instrument>();
        let f = state.frame();
        if let Some(ch) = state.requested_channel_tab.take() {
            self.channel_page = ChannelPage::Views;
            self.settings_logic = false;
            self.settings_channel = Some(ch);
            self.settings_system = false;
        }
        if std::mem::take(&mut state.logic_tab_requested) {
            self.settings_logic = true;
            self.settings_system = false;
        }
        if state.generator_open || state.fra.open || state.fixture.open || state.replay.open || state.network.open {
            self.settings_logic = false;
            self.settings_system = true;
        }
        let edit = if self.has_channel_tabs { self.settings_channel.unwrap_or(Channel::Ch1) } else { state.selected_channel() };
        if self.channel_page == ChannelPage::Statistics { state.start_statistics(edit); }
        let mode = state.channel_modes[edit.index()];
        let edit_meter = state.channel_meters[edit.index()];
        let active_channel = state.active_channel();
        let confirmed_enabled = state.snapshot.as_ref().and_then(|s| s.channel_enabled);
        let enabled = confirmed_enabled.unwrap_or([false; 4]);
        let channels_changed = self.drawn_channels != Some((confirmed_enabled, active_channel));
        let layout = state.channel_layout;
        let frames = state.channel_frames();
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
        let empty_status = if f.is_none() { state.status() } else { "" };
        let empty_status_changed = self.drawn_empty_status != empty_status;
        if empty_status_changed {
            self.drawn_empty_status.clear();
            self.drawn_empty_status.push_str(empty_status);
        }
        if !state.viewer { stream::publish(state.snapshot.as_deref()); }
        let active_meter = state.meter();
        let meter = active_meter && !native_plot && enabled.iter().filter(|v| **v).count() <= 1;
        let focus = state.focus;
        let overlays_visible = state.overlays_visible;
        let touch_locked = state.touch_locked;
        let waterfall = mode.is_3d();
        let system_page = self.has_channel_tabs && self.settings_system && !state.trigger_menu && !self.settings_logic;
        let logic_page = self.has_channel_tabs && self.settings_logic && !state.trigger_menu;
        let confirming = state.confirm_default && !focus && self.has_reset_confirm;
        let channel_page = !state.trigger_menu && !system_page && !logic_page && !confirming;
        let fra_open=state.fra.open;let fixture_open=state.fixture.open;
        let full_meter = has_meter_workspace && fixture_open;
        let fps_visible = state.show_fps && focus && !full_meter && state.raw.source.is_none();
        let generator_open = state.generator_open;
        let replay_open = state.replay.open;
        let network_open=state.network.open;
        let generator = state.snapshot.as_ref().and_then(|s|s.setup.generator);
        let menu = state.trigger_menu;
        let trigger = state.trigger();
        let options = state.snapshot.as_ref().map_or_else(Default::default, |s| s.setup.options[edit.index()]);
        let options_changed = self.shown_options != Some((edit, options));
        self.shown_options = Some((edit, options));
        let dirty = std::mem::take(&mut state.dirty) || force || channels_changed || options_changed;
        let hide_hint = self.controls_hint_until.is_some_and(|until| Instant::now() >= until);
        if hide_hint { self.controls_hint_until = None; }
        if dirty {
            let trace_colors = state.trace_colors;
            self.panel.widget(cx, ids!(touch_unlock)).set_visible(cx, touch_locked);
            if self.last_touch_lock != touch_locked {
                self.last_touch_lock = touch_locked;
                self.cancel_raw_contact(cx);
                self.settings_swipe = None;
                self.unlock_contact = None;
                if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() { plot.cancel_swipe(cx); }
            }
            let controls_toggle = self.panel.widget(cx, ids!(controls_toggle));
            self.panel.widget(cx, ids!(fps_badge)).set_visible(cx, fps_visible);
            controls_toggle.set_text(cx, if focus { "Settings" } else { "Close" });
            let show_settings = cx.get_global::<Instrument>().raw.source.is_none();
            controls_toggle.set_visible(cx, show_settings && (!self.has_settings_modal || focus) &&
                (!focus || overlays_visible && (cfg!(target_os="macos") || meter || self.controls_hint_until.is_some())));
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                plot.set_trace_colors(trace_colors);
                for i in 0..4 {
                    if !enabled[i] || frames[i].is_none() || meter {
                        plot.clear_channel(i);
                    }
                }
            }
            self.panel.redraw(cx);
        }
        if dirty && self.panels_loaded {
            let state = cx.get_global::<Instrument>();
            let depth = state.waterfall_depth;
            let groups = state.view_groups;
            let zoomed = state.wave_zoom;
            let phase_axes = state.phase_inputs[edit.index()];
            let show_peaks = state.fft_markers[edit.index()];
            let comparison = state.fft_comparison[edit.index()];
            self.sync_raw_controls(cx);
            self.sync_appearance(cx);
            let sync = cx.get_global::<Instrument>().screen_sync_enabled;
            self.panel.widget(cx, ids!(screen_sync_toggle)).set_text(cx, if sync { "Screen sync   On" } else { "Screen sync   Off" });
            highlight_button(cx, &self.panel, ids!(screen_sync_toggle), sync);
            self.panel.widget(cx, ids!(reset_confirm)).set_visible(cx, confirming);
            self.panel.widget(cx, ids!(logic_inputs)).set_visible(cx,!self.settings_bus);
            self.panel.widget(cx, ids!(bus_panel)).set_visible(cx,self.settings_bus);
            self.panel.widget(cx, ids!(logic_settings)).set_visible(cx, logic_page && !confirming);
            show_input_tab(cx, &self.panel, ids!(tab_logic), ids!(logic_tile), logic_page);
            let pen = cx.get_global::<Instrument>().trace_weight;
            for (id, weight) in [(ids!(weight_fine),1.),(ids!(weight_normal),2.5),(ids!(weight_bold),4.),(ids!(weight_max),6.)] {
                highlight_button(cx,&self.panel,id,(weight-pen).abs()<0.01);
            }
            highlight_button(cx, &self.panel, ids!(wave_zoom), zoomed);
            self.panel.widget(cx, ids!(touch_lock_toggle)).set_text(cx, if touch_locked { "Unlock touch" } else { "Lock touch" });
            let group_target = if self.has_channel_tabs { Some(edit).filter(|c| enabled[c.index()]) } else { active_channel };
            if !self.has_settings_modal { self.panel.widget(cx, ids!(controls_drawer)).set_visible(cx, !focus); }
            self.panel.widget(cx, ids!(render_settings)).set_visible(cx, !meter);
            self.panel.widget(cx, ids!(depth_controls)).set_visible(cx, waterfall && !meter);
            for (id, choice) in LAYOUT_KEYS {
                highlight_button(cx, &self.panel, id, layout == choice);
            }
            if !focus {
                let mut show_group = false;
                if let Some(ch) = group_target {
                    let group = groups[ch.index()];
                    let members: Vec<_> = CHANNELS.into_iter().filter(|member| groups[member.index()] == group)
                        .map(|member| format!("CH{}", member.number())).collect();
                    let separate = self.panel.widget(cx, ids!(unmerge_channel));
                    separate.set_text(cx, &format!("Separate CH{}", ch.number()));
                    separate.set_visible(cx, members.len() > 1);
                    show_group = members.len() > 1;
                    for (i, id) in MERGE_KEYS.into_iter().enumerate() {
                        let available = enabled[i] && groups[i] != group;
                        self.panel.widget(cx, id).set_visible(cx, available);
                        show_group |= available;
                    }
                    let title = format!("PANE   {}", members.join(" + "));
                    self.panel.label(cx, ids!(pane_members)).set_text(cx, &title);
                }
                self.panel.widget(cx, ids!(group_controls)).set_visible(cx, show_group);
            }
            if channel_page {
                for (id, on) in [(ids!(probe_1), options.probe_ratio == Some(1.0)),
                    (ids!(probe_10), options.probe_ratio == Some(10.0)),
                    (ids!(bw_full), options.bandwidth == Some(input_options::Bandwidth::Full)),
                    (ids!(bw_20), options.bandwidth == Some(input_options::Bandwidth::Megahertz(20))),
                    (ids!(bw_auto), options.bandwidth == Some(input_options::Bandwidth::Auto))] {
                    highlight_button(cx, &self.panel, id, on);
                }
                let ratio = options.probe_ratio.map_or_else(|| "—".into(), |value| format!("{value}×"));
                let band = options.bandwidth.map_or_else(|| "—".into(), |b| b.label());
                self.panel.label(cx, ids!(probe_label)).set_text(cx, &format!("PROBE   {ratio}"));
                self.panel.label(cx, ids!(bandwidth_label)).set_text(cx, &format!("BANDWIDTH   {band}"));
            }
            let trace_width = self.panel.widget(cx, ids!(channel_trace_width));
            trace_width.set_visible(cx, channel_page && self.channel_page == ChannelPage::Views && !edit_meter && matches!(mode, RenderMode::Trace | RenderMode::Phosphor));
            for id in [ids!(channel_trace_width), ids!(plot_trace_width)] {
                let slider = self.panel.slider(cx, id);
                if slider.value().is_some_and(|width| width != pen) { slider.set_value(cx, pen); }
            }
            let phase = channel_page && mode == RenderMode::Phase && !edit_meter;
            self.panel.widget(cx, ids!(fft_marker_controls)).set_visible(cx, channel_page && mode.is_spectrum() && !edit_meter);
            highlight_button(cx, &self.panel, ids!(fft_marker_toggle), show_peaks);
            self.panel.widget(cx, ids!(fft_marker_toggle)).set_text(cx, if show_peaks { "Peak markers   On" } else { "Peak markers   Off" });
            self.panel.widget(cx, ids!(fft_compare_mode)).set_text(cx, &format!("FFT trace   {}   ›", comparison.label()));
            highlight_button(cx, &self.panel, ids!(fft_compare_mode), comparison != spectrum::CompareMode::Live);
            self.panel.view(cx, ids!(phase_source_controls)).set_visible(cx, phase);
            if phase {
                for (axis, keys) in PHASE_SOURCE_KEYS.iter().enumerate() {
                    for (i, id) in keys.iter().enumerate() {
                        highlight_button(cx, &self.panel, id, phase_axes[axis].index() == i);
                    }
                }
            }
            for (id, choice) in RENDER_CHOICES {
                highlight_button(cx, &self.panel, id, mode == choice && !edit_meter);
            }
            self.panel.label(cx, ids!(depth_label)).set_text(cx, &format!("Depth   {:.0}%", depth * 100.0));
            let examples = confirmed_enabled.is_some_and(|mask| !mask[edit.index()]);
            self.panel.widget(cx, ids!(preview_example_note)).set_visible(cx, examples);
            self.panel.label(cx, ids!(editor_title)).set_text(cx, &format!("CH{} views", edit.number()));
            for (i, id) in EDIT_TABS.into_iter().enumerate() {
                show_input_tab(cx, &self.panel, id, EDIT_TILES[i], channel_page && edit.index() == i);
            }
            for (id, on) in [(ids!(system_tab), system_page), (ids!(mode_meter), edit_meter)] {
                highlight_button(cx, &self.panel, id, on);
            }
            highlight_button(cx, &self.panel, ids!(scope_tab), !active_meter);
            highlight_button(cx, &self.panel, ids!(meter_tab), active_meter);
            highlight_button(cx, &self.panel, ids!(trigger_tab), menu);
            self.panel.widget(cx, ids!(drawer_settings)).set_visible(cx, channel_page);
            self.panel.widget(cx, ids!(settings_body_row)).set_visible(cx, !confirming);
            self.panel.widget(cx, ids!(settings_page_content)).set_visible(cx, !self.theme_palette_open);
            self.panel.widget(cx, ids!(theme_controls)).set_visible(cx, self.theme_palette_open);
            self.panel.widget(cx, ids!(channel_input_page)).set_visible(cx, self.channel_page == ChannelPage::Input);
            self.panel.widget(cx, ids!(input_title)).set_text(cx, &format!("CH{} analog input", edit.number()));
            self.panel.widget(cx, ids!(settings_columns)).set_visible(cx, self.channel_page == ChannelPage::Views);
            self.panel.widget(cx, ids!(timing_panel)).set_visible(cx, self.channel_page == ChannelPage::Measurements);
            self.panel.widget(cx, ids!(statistics_panel)).set_visible(cx, self.channel_page == ChannelPage::Statistics);
            self.panel.widget(cx, ids!(system_panel)).set_visible(cx, system_page && !fra_open && !generator_open && !fixture_open && !replay_open && !network_open && !confirming);
            self.panel.widget(cx,ids!(network_panel)).set_visible(cx,system_page && network_open && !confirming);
            self.panel.widget(cx,ids!(replay_panel)).set_visible(cx,system_page && replay_open && !confirming);
            self.panel.widget(cx, ids!(fixture_workspace)).set_visible(cx, full_meter);
            self.panel.widget(cx, ids!(instrument_workspace)).set_visible(cx, !full_meter);
            self.panel.widget(cx, ids!(fixture_panel)).set_visible(cx, full_meter || system_page && fixture_open && !confirming);
            let voltage = full_meter && cx.get_global::<Instrument>().fixture.voltage_input.is_some();
            self.panel.widget(cx, ids!(fixture_history)).set_visible(cx, voltage);
            self.panel.widget(cx, ids!(fixture_meter_open)).set_visible(cx,channel_page && edit_meter);
            self.panel.widget(cx, ids!(fra_panel)).set_visible(cx, system_page && fra_open && !confirming);
            self.panel.widget(cx, ids!(generator_panel)).set_visible(cx, system_page && generator_open && !confirming);
            self.panel.widget(cx, ids!(trigger_panel)).set_visible(cx, menu && !confirming);
            self.panel.widget(cx, ids!(scope_panel)).set_visible(cx, !meter);
            self.panel.widget(cx, ids!(dc_summary)).set_visible(cx, !meter);
            self.panel.widget(cx, ids!(meter_panel)).set_visible(cx, meter);
        }
        if !cfg!(target_os="macos") && !dirty && hide_hint && focus && !meter {
            self.panel.widget(cx, ids!(controls_toggle)).set_visible(cx, false);
        }
        let selection = trigger.map(|t| (t.sweep, t.source, t.slope));
        if menu && (dirty || selection != self.trigger_selection) {
            self.trigger_selection = selection;
            for (id, command) in TRIGGER_CHOICES {
                let selected = trigger.is_some_and(|t| match command {
                    Control::TriggerSweep(v) => v == t.sweep,
                    Control::TriggerSource(v) => t.source == TriggerSource::Channel(v),
                    Control::TriggerSlope(v) => v == t.slope,
                    _ => false,
                });
                highlight_button(cx, &self.panel, id, selected);
            }
        }
        // Repeated reads of one acquisition add nothing to either history.
        // Time-dependent shaders keep animating with the cached draw list.
        if (dirty || channels_changed) && !focus {
            for (i, (toggle, select)) in CHANNEL_KEYS.iter().enumerate() {
                if self.has_channel_tabs {
                    show_input_switch(cx, &self.panel, toggle, confirmed_enabled.map(|mask| mask[i]));
                } else {
                    highlight_button(cx, &self.panel, toggle, enabled[i]);
                }
                highlight_button(cx, &self.panel, select, active_channel == Some(CHANNELS[i]));
            }
        }
        self.drawn_channels = Some((confirmed_enabled, active_channel));
        if moving || scroll_meter || channels_changed || waveform != self.drawn_waveforms || spectrum_result != self.drawn_spectrum_result || comparison_stamp != self.drawn_comparison || dirty || empty_status_changed {
            if !meter && !full_meter { self.panel.widget(cx, ids!(plot)).redraw(cx); }
            // Refresh the badge only alongside work that already draws the display.
            if fps_visible {
                let rate = display_fps.round() as u32;
                if self.drawn_fps != Some(rate) {
                    self.panel.widget(cx, ids!(fps_value)).set_text(cx, &format!("{rate} FPS"));
                    self.drawn_fps = Some(rate);
                }
            }
            self.drawn_waveforms = waveform;
            self.drawn_spectrum_result = spectrum_result;
            self.drawn_comparison = comparison_stamp;
        }
        if !self.panels_loaded && focus { return; }
        let gallery = !self.theme_palette_open && channel_page && self.channel_page == ChannelPage::Views && !focus;
        let live_gallery = gallery && enabled[edit.index()];
        let detached = live_gallery && self.settings_motion.amount == 1.0 && !self.preview_layer.is_empty();
        let layer_changed = if let Some(mut layer) = self.preview_layer.borrow_mut::<plot::DsoPreviewLayer>() {
            let changed = layer.active != detached;
            layer.active = detached;
            changed
        } else { false };
        if dirty || layer_changed || (live_gallery && !detached) {
            for tile in &self.preview_tiles {
                if let Some(mut p) = tile.borrow_mut::<plot::DsoPlot>() {
                    p.detach_preview(detached);
                    p.set_preview_channel(edit);
                }
                if gallery || layer_changed { tile.redraw(cx); }
            }
        }
        if detached || layer_changed { self.preview_layer.redraw(cx); }
        self.tick_logic(cx, logic_page, !focus, enabled.iter().any(|&on| on), dirty || channels_changed);
        if self.has_controls_drawer && focus && !meter { return; }
        // Update text independently from the waveform refresh cadence.
        if !(dirty || self.last_labels.is_none_or(|t| t.elapsed() >= Duration::from_millis(150))) { return; }
        self.last_labels = Some(Instant::now());
        let label = |cx: &mut Cx, path: &[LiveId], s: &str| self.panel.label(cx, path).set_text(cx, s);
        // Optional custom-panel readout pinned to CH1 across front-panel selection changes.
        let ch1_digits = self.panel.label(cx, ids!(ch1_dc_digits));
        let ch1_note = self.panel.label(cx, ids!(ch1_dc_note));
        if !ch1_digits.is_empty() || !ch1_note.is_empty() {
            let (value, note) = dc_readout(frames[0].as_deref());
            ch1_digits.set_text(cx, &value);
            ch1_note.set_text(cx, note);
        }
        if logic_page && self.settings_bus { self.show_bus(cx); }
        let state = cx.get_global::<Instrument>();
        let status = state.status().to_owned();
        let online = state.snapshot.as_ref().is_some_and(|s| s.channel_enabled.is_some());
        let status = if let Some((_, err)) = self.last_error.as_ref().filter(|(t, _)| t.elapsed().as_secs() < 4) {
            err.as_str()
        } else { &status };
        let input_setup = if self.has_channel_tabs { state.channel_setup(edit) } else {
            f.as_ref().map(|f| (f.volts_per_div, f.offset_volts, f.coupling))
        };
        let horizontal = state.snapshot.as_ref().and_then(|s| s.setup.horizontal);
        let ip = state.snapshot.as_ref().and_then(|s| s.ethernet_ip).or_else(||state.network.verified_ipv4()).map(|ip| ip.to_string());
        let cursor_text = format!("CH{} cursors  ·  {}", state.selected_channel().number(), state.cursors.mode_name());
        let hist = state.history_record().map_or_else(|| "Live".to_owned(), |id| format!("Record {id}"));
        label(cx, ids!(cursor_label), &cursor_text);
        label(cx, ids!(history_label), &hist);
        if fixture_open {
            self.show_fixture(cx);
            if self.panel.widget(cx, ids!(fixture_history)).visible() { self.panel.widget(cx, ids!(fixture_trend)).redraw(cx); }
        }
        if fra_open { self.show_fra(cx); }
        if replay_open { self.show_replay(cx); }
        if network_open { self.show_network(cx); }
        if generator_open { self.show_generator(cx, generator); }
        label(cx, ids!(ethernet_ip), ip.as_deref().unwrap_or("Unavailable"));
        label(cx, ids!(link_state), status);
        let f = f.as_deref();
        let channel = active_channel.map(|ch| format!("CH{}", ch.number())).unwrap_or_else(|| "INPUT".into());
        label(cx, ids!(channel_tag), &channel);
        label(cx, ids!(meter_channel), &format!("{channel}  /  METER"));
        let trig_status = trigger.map(|t| t.status).or_else(|| f.map(|f| f.trigger_status));
        let free_running = trigger.is_some_and(|t| t.sweep == TriggerSweep::FreeRun && t.status != TriggerStatus::Stopped);
        let state_text = match trig_status {
            Some(TriggerStatus::Stopped) => "STOP",
            Some(_) if free_running => "FREE RUN",
            Some(TriggerStatus::Waiting) => "WAIT",
            Some(_) => "RUN",
            None if online => "NO DATA",
            None => "OFFLINE",
        };
        label(cx, ids!(run_state), state_text);
        if menu {
            let family = cx.get_global_ref::<Instrument>().and_then(|s| s.snapshot.as_ref()).map_or_else(Default::default, |s| s.setup.trigger_family);
            self.show_trigger_family(cx, family);
            let state = if free_running { "FREE RUN" } else { trig_status.map(trigger_status_text).unwrap_or("NO READBACK") };
            label(cx, ids!(trig_state), state);
            let role = match family.family {
                Some(trigger_family::Family::Delay) => "INPUT A",
                Some(trigger_family::Family::SetupHold) => "DATA",
                _ => "SOURCE",
            };
            let source = match trigger.map(|t| t.source) {
                Some(TriggerSource::Digital(n)) => format!("{role}   D{n}"),
                Some(TriggerSource::Reference(n)) => format!("{role}   REF{n}"),
                Some(TriggerSource::Channel(_)) => role.to_owned(),
                None => format!("{role}   —"),
            };
            label(cx, ids!(trig_source_label), &source);
            let level = trigger.map(|t| t.level_volts).or_else(|| f.map(|f| f.trigger_level));
            label(cx, ids!(trig_level), &volts(level.unwrap_or(f64::NAN), 3));
        }
        let (dc, note) = dc_readout(f);
        label(cx, ids!(meter_digits), &dc);
        label(cx, ids!(meter_note), note);
        let horizontal = horizontal.or_else(|| f.map(|f| (f.seconds_per_div, f.delay_seconds)));
        label(cx, ids!(time_div), &horizontal.map(|(scale, _)| seconds(scale, 2)).unwrap_or_else(|| "—".into()));
        label(cx, ids!(delay_value), &horizontal.map(|(_, delay)| seconds(delay, 3)).unwrap_or_else(|| "—".into()));
        let f = if self.has_channel_tabs && channel_page { frames[edit.index()].as_deref() } else { f };
        let (dc, note) = dc_readout(f);
        if channel_page && self.channel_page == ChannelPage::Statistics {
            self.show_statistics(cx, edit, enabled[edit.index()], f.is_some());
        }
        if channel_page && self.channel_page == ChannelPage::Measurements {
            let result = f.map(Frame::timing).unwrap_or(Err(if enabled[edit.index()] { "Waiting for waveform" } else { "Input off" }));
            let reading = result.ok();
            let hz = reading.map_or_else(|| "—".into(), |r| quantity(r.frequency_hz, 4, "Hz",
                &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (0.001, "m")]));
            let period = reading.map_or_else(|| "—".into(), |r| seconds(r.period_seconds, 4));
            let duty = reading.map_or_else(|| "—".into(), |r| format!("{:.1} %", r.positive_duty_percent));
            let info = result.map_or_else(str::to_owned, |r| format!("{}  ·  {} aperture  ·  {} complete cycles",
                if r.source == "timed_raw" { "RAW samples" } else { "Display samples" }, seconds(r.aperture_seconds, 4), r.cycles));
            let vpp = f.filter(|f| !f.clipped).map_or_else(|| "—".into(), |f| volts(f.max_volts - f.min_volts, 4));
            label(cx, ids!(timing_title), &format!("CH{} measurements", edit.number()));
            label(cx, ids!(timing_frequency), &hz);
            label(cx, ids!(timing_period), &period);
            label(cx, ids!(timing_duty), &duty);
            label(cx, ids!(timing_note), &info);
            label(cx, ids!(timing_voltage), &format!("DC  {dc}     ·     Peak to peak  {vpp}"));
        }
        label(cx, ids!(dc_digits), &dc);
        label(cx, ids!(dc_note), note);
        let stat = |cx: &mut Cx, path: &[LiveId], value: Option<f64>| label(cx, path, &volts(value.unwrap_or(f64::NAN), 3));
        stat(cx, ids!(stat_min), f.map(|f| f.min_volts));
        stat(cx, ids!(stat_max), f.map(|f| f.max_volts));
        stat(cx, ids!(stat_p2p), f.map(|f| f.max_volts - f.min_volts));
        stat(cx, ids!(stat_rms), f.map(|f| f.rms_volts));
        label(cx, ids!(volts_div), &input_setup.map(|v| format!("{}/div", volts(v.0, 2))).unwrap_or_else(|| "— /div".into()));
        label(cx, ids!(offset), &input_setup.map(|v| volts(v.1, 3)).unwrap_or_else(|| "— V".into()));
        let coupling = input_setup.map(|v| v.2);
        if self.has_channel_tabs && channel_page && (dirty || self.shown_coupling != Some((edit, coupling))) {
            let title = match coupling { Some(Coupling::DC50) => "COUPLING   DC · 50 Ω", None => "COUPLING   —", _ => "COUPLING" };
            label(cx, ids!(coupling_label), title);
            self.shown_coupling = Some((edit, coupling));
            for (id, coupling) in COUPLING_KEYS {
                highlight_button(cx, &self.panel, id, input_setup.is_some_and(|v| v.2 == coupling));
            }
        }
        label(cx, ids!(sampling), &f.map(|f| format!("{} POINTS", f.samples.len())).unwrap_or_else(|| "AWAITING DATA".into()));
        label(cx, ids!(sample_rate), &f.map(|f| {
            format!("ADC  {}", quantity(f.adc_sample_rate_hz, 3, "Sa/s", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., "")]))
        }).unwrap_or_default());
        let capture_rate = match f {
            Some(f) => format!("{display_fps:.1} display fps   ·   {:.1} HW frames/s   ·   {:.1} reads/s",
                f.hardware_fps, f.transfer_fps),
            None => String::new(),
        };
        label(cx, ids!(capture_rate), &capture_rate);
    }
}

#[test]
fn deferred_panels_follow_the_current_layout() {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    cx.set_global(Instrument::default());
    let mut app = cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        plot::script_mod(vm);
        splash_api::install(vm);
        let mut app = App::script_new(vm);
        let root = script_eval!(vm, {
            use mod.widgets.*
            View{instrument_host := View{}}
        });
        app.ui = WidgetRef::script_from_value(vm, root);
        app
    });
    let install = |cx: &mut Cx, app: &mut App, source: &str| {
        cx.with_vm(|vm| {
            vm.capture_errors();
            vm.eval_transient(ScriptMod::new("", "dso-test", "layout.splash", 0, 0, source, &[]));
            assert_eq!(vm.take_errors().len(), 0);
        });
        app.swap_layout(cx);
    };
    install(&mut cx, &mut app, PANEL);
    assert!(!app.panels_loaded);
    let plot = app.panel.widget(&cx, ids!(plot));
    assert!(!plot.is_empty());
    for (_, slot, name) in PANEL_MOUNTS {
        assert!(!app.panel.widget(&cx, &[slot]).is_empty());
        assert!(app.panel.widget(&cx, &[name]).is_empty());
    }
    app.load_visible_panels(&mut cx);
    assert!(!app.panels_loaded);
    cx.get_global::<Instrument>().set_focus(false);
    app.load_visible_panels(&mut cx);
    assert!(app.has_settings_modal && app.has_channel_tabs && app.has_logic_pane);
    for (_, slot, name) in PANEL_MOUNTS {
        assert!(app.panel.widget(&cx, &[slot]).is_empty());
        assert!(!app.panel.widget(&cx, &[name]).is_empty());
    }
    let modal = app.panel.widget(&cx, ids!(settings_modal));
    app.ensure_panels_loaded(&mut cx);
    assert_eq!(app.panel.widget(&cx, ids!(settings_modal)).widget_uid(), modal.widget_uid());
    assert_eq!(app.panel.widget(&cx, ids!(plot)).widget_uid(), plot.widget_uid());

    install(&mut cx, &mut app, "use mod.widgets.*\nmod.dso.layout(View{settings_mount := View{} settings_modal := View{custom := Label{}}})");
    assert!(app.panels_loaded && app.has_settings_modal);
    app.ensure_panels_loaded(&mut cx);
    assert!(!app.panel.widget(&cx, ids!(custom)).is_empty());
    assert!(!app.has_channel_tabs);
    install(&mut cx, &mut app, include_str!("bin/dsoctl/voltage.splash"));
    assert!(app.panels_loaded && !app.has_settings_modal);
    install(&mut cx, &mut app, PANEL);
    assert!(app.panels_loaded && app.has_settings_modal && app.has_channel_tabs);
}
