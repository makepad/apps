#![forbid(unsafe_code)]
use super::*;
use crate::pane_overlays::PaneOverlay;

/// How soon the app ticks by itself after an event, or while something moves, when no frame is
/// asked for.
const UNSEEN_TICK: Duration = Duration::from_millis(100);
/// Between two looks while another app has the display and the scope works.
const HELD_TICK: Duration = Duration::from_micros(16_667);

impl Instrument {
    /// No pane is in sight: only comparisons still gather spectra.
    fn watch_compared_spectra(&self) {
        let Some(capture) = &self.capture else { return };
        capture.set_spectrum_mask(CHANNELS.iter().filter(|ch| self.fft_comparison[ch.index()] != spectrum::CompareMode::Live)
            .fold(0, |mask, ch| mask | 1 << ch.index()));
    }

    /// Whether nothing changes before the next event: the scope captures nothing, no panel with
    /// work of its own is open, no output is driven and no viewer is connected.
    /// A finished task signals the UI, which is an event.
    fn at_rest(&self) -> bool {
        let captures = self.capture.as_ref().is_some_and(|capture| {
            let latest = capture.latest();
            latest.channel_enabled != Some([false; 4]) && latest.trigger.is_none_or(|t| t.status != TriggerStatus::Stopped)
        });
        let panels = !self.focus || self.audio.open || self.fixture.open || self.replay.open || self.fra.open || self.network.open
            || self.usb_gadget.open || self.ascii_card.open || self.desk.on || self.raw.source.is_some() || self.bus.live || self.bus_log_watch;
        let work = self.dirty || self.raw.download.is_some() || self.raw.event_io.applying() || self.pending_layout.is_some();
        let shared = self.viewer || screen_link::connected() || stream::generator_requested() || stream::trigger_path_requested();
        !(captures || panels || work || shared || self.fixture.armed() || self.replay.holds_output())
    }
}

impl App {
    pub(super) fn handle_logic_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let Some(logic) = inst(cx).capture.as_ref().map(|c| c.logic()) else { return; };
        for id in self.panel.clicks(cx, actions) {
            let command = if let Some(n) = LOGIC_LINES.iter().position(|line| *line == id) {
                Control::LogicLine(n as u8, logic.lines & (1 << n) == 0)
            } else {
                let (pod, step) = match id {
                    id!(logic_p1_less) => (0, -0.1),
                    id!(logic_p1_more) => (0, 0.1),
                    id!(logic_p2_less) => (1, -0.1),
                    id!(logic_p2_more) => (1, 0.1),
                    _ => continue,
                };
                let Some(thresholds) = logic.thresholds else { continue };
                let value = ((thresholds[pod] + step) * 10.).round() / 10.;
                Control::LogicThreshold(pod as u8 + 1, value.clamp(-15.,15.))
            };
            self.report(inst(cx).set(command));
        }
    }

    /// Has the FFT run for the channels whose spectrum a pane, an overlay, a card or a preview
    /// shows, a swipe is about to show, or a comparison gathers. `gallery` previews one channel.
    fn tick_spectra(&self, cx: &mut Cx, enabled: [bool; 4], panes: [Preset; 4], moving: bool, gallery: Option<Channel>) {
        let state = inst(cx);
        let Some(capture) = &state.capture else { return };
        let spectral = |preset| matches!(preset, Preset::Wave(mode) if mode.is_spectrum());
        let selected = state.desk.on && (state.desk.card(desktop_mode::CardKind::Lens).open
            || self.bench.plan.panes.iter().any(|(_, show)| matches!(show, desktop_mode::Show::View(mode, _) if mode.is_spectrum())));
        let strip = self.shows_spectrum_strip(state);
        let swiping = moving || state.screen_slide.is_some_and(|slide| slide.position != 0);
        let shown = |ch: Channel| {
            let i = ch.index();
            spectral(panes[i]) || state.shown_overlay(ch, PaneOverlay::Fft) || gallery == Some(ch)
                || state.fft_comparison[i] != spectrum::CompareMode::Live
                || strip || state.desk.on && spectral(state.preset(ch)) || selected && ch == state.selected_channel()
                || swiping && CHANNELS.iter().any(|&member| state.group_mask(ch) & (1 << member.index()) != 0
                    && [false, true].into_iter().any(|next| spectral(state.swipe_neighbor(member, next))))
        };
        let mask = CHANNELS.iter().filter(|ch| enabled[ch.index()] && shown(**ch)).fold(0u8, |mask, ch| mask | 1 << ch.index());
        capture.set_spectrum_mask(mask);
    }

    /// Split shows a spectrum below the traces while they share one pane. Channels in panes of
    /// their own have none.
    fn shows_spectrum_strip(&self, state: &Instrument) -> bool { state.desk.split() && self.bench.plan.scene.is_some() }

    pub(super) fn tick_logic(&mut self, cx: &mut Cx, logic_page: bool, menu_open: bool, force: bool) {
        let instrument = inst(cx);
        let Some(capture) = &instrument.capture else {
            if menu_open && force { show_input_switch(cx, &self.panel, id!(enable_logic), None); }
            return;
        };
        capture.watch_generator((!instrument.focus && instrument.generator_open) || stream::generator_requested());
        capture.watch_trigger_path((!instrument.focus && instrument.trigger_menu) || stream::trigger_path_requested());
        let logic = capture.logic();
        if let Some(trace) = &logic.trace { instrument.usb_gadget.passthrough.observe_logic(trace); }
        // A passive state read discovers front-panel/external changes. Full blocks are
        // read for the digital UI, an active digital log, or a subscribed stream viewer.
        let overlaid = CHANNELS.iter().any(|&ch| instrument.shown_overlay(ch, PaneOverlay::Logic));
        capture.watch_logic(self.has_logic_pane || overlaid || instrument.desk.needs_logic() || instrument.ascii_needs_bus() || menu_open || instrument.bus_log_watch || stream::logic_requested());
        let enabled = instrument.snapshot.as_ref().and_then(|s| s.channel_enabled).unwrap_or([false;4]);
        // Each enabled input keeps a timed FFT history, even when another view is visible.
        // Uniform display records already supply it; capture adds RAW pages only for envelopes.
        let analysis_mask = enabled.iter().enumerate().fold(0u8, |mask, (i, &on)| mask | (u8::from(on) << i));
        let fixture_mask = if instrument.grid_meter_inputs_needed() || instrument.fixture.open && instrument.fixture.voltage_input.is_none() { 0b11 } else { 0 };
        capture.watch_phase(if stream::phase_requested() { 0x0f } else { analysis_mask | fixture_mask });
        if instrument.panel_render_held { return; }
        let stamp = (logic.enabled, logic.probe, logic.lines, logic.trace.as_ref().map(|r| r.hardware_frames));
        if force || Some(stamp) != self.logic_view_stamp {
            let previous = self.logic_view_stamp;
            let on = logic.enabled == Some(true);
            // The input switch also enables logic directly, without opening its tab.
            if on && !self.has_logic_pane && self.logic_view_stamp.is_some_and(|last| last.0 == Some(false)) {
                self.mount_logic_pane(cx);
            }
            self.logic_view_stamp = Some(stamp);
            if self.has_logic_pane {
                self.panel.widget(cx, ids!(logic_plot)).redraw(cx);
            }
            if overlaid { self.panel.widget(cx, ids!(plot)).redraw(cx); }
            if menu_open {
                // A new sample block refreshes the plot independently of the controls.
                if force || previous.is_none_or(|last| last.0 != logic.enabled) {
                    show_input_switch(cx, &self.panel, id!(enable_logic), logic.enabled);
                }
                if logic_page && (force || previous.is_none_or(|last| last.2 != logic.lines)) {
                    for (line,id) in LOGIC_LINES.into_iter().enumerate() {
                        self.panel.ui(cx).active(id, logic.lines & (1<<line) != 0);
                    }
                }
            }
        }
        if logic_page && menu_open && !self.settings_bus && (force || self.last_labels.is_none_or(|t| t.elapsed() >= Duration::from_millis(150))) {
            sync_label(cx, &self.panel, ids!(logic_status), |_| &logic.status);
            sync_label(cx, &self.panel, ids!(logic_record), |_| fmt::from_fn(|f| match (logic.probe, &logic.trace) {
                (Some(false), _) => f.write_str("Connect the digital probe to the LA port"),
                (_, Some(r)) => write!(f, "{} samples · {}",r.words.len(),Quantity::seconds(r.x_increment,3)),
                (Some(true), None) => f.write_str("Probe connected"),
                _ => f.write_str("Probe detection unavailable"),
            }));
            for (pod,id) in [ids!(logic_threshold1),ids!(logic_threshold2)].into_iter().enumerate() {
                sync_label(cx, &self.panel, id, |_| OrDash(logic.thresholds.map(|v| Quantity::amount(v[pod],2,MathUnit::Volts))));
            }
        }
    }

    /// Passes the scope's stream in from the web page that hosts this viewer, and this
    /// viewer's requests and controls out.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn serve_host_page(&mut self, cx: &mut Cx, event: &Event) {
        const LINES: u32 = 2;
        let Some(capture) = &inst(cx).capture else { return };
        if let Event::WebHostBytes(message) = event { capture.host_bytes(message.channel, &message.bytes); }
        if let Some(lines) = capture.host_lines() { cx.send_web_host_bytes(LINES, lines); }
    }

    pub(super) fn tick_screenshot(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut inst(cx).save_picture) && self.pending_picture.is_none() {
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
        let mut state = Instrument::default();
        state.theme=display_appearance::Theme::load();
        state.overlays_visible = display_appearance::load_numbers();
        state.swipe_sets = display_appearance::load_swipe_sets();
        state.load_probes(&display_appearance::load_probes());
        state.show_fps = display_appearance::load_show_fps();
        state.display = display_appearance::display_port();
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
                #[cfg(target_arch = "wasm32")]
                capture.use_threads(cx.thread_spawner());
                state.snapshot = Some(capture.latest());
                state.capture = Some(capture);
            }
            Err(reason) => state.startup_error = reason,
        }
        state.ui_mode = display_appearance::load_ui_mode(state.viewer);
        // Only the DSO that reads the instrument has its stream to pass on. One started beside
        // the instrument's own leaves the usual port to it.
        #[cfg(not(target_arch = "wasm32"))]
        let usual = if lane { web_remote::Ports::NONE } else { web_remote::Ports::usual(cfg!(makepad_os)) };
        #[cfg(not(target_arch = "wasm32"))]
        match web_remote::Ports::chosen(&std::env::args().skip(1).collect::<Vec<_>>(), |name| std::env::var(name).ok(), usual) {
            Ok(ports) if !state.viewer => web_remote::serve(ports),
            Ok(_) => {}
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
        self.next = cx.new_next_frame_app();
    }

    /// The scope's screen can be off while its HDMI output shows the desktop: no frame is asked
    /// for then. The front-panel keys, the viewers' controls and the screen they share go on.
    /// An app at rest is not ticked again before the next event.
    pub(super) fn unseen_tick(&mut self, cx: &mut Cx) {
        if self.frame_ticked.is_none_or(|at| at.elapsed() >= UNSEEN_TICK) { self.tick(cx, false); }
        self.unseen_timer = Timer::empty();
        if self.pending_picture.is_some() || !inst(cx).at_rest() { self.arm_unseen_tick(cx); }
    }

    /// Whatever an event left to do is done within `UNSEEN_TICK`.
    fn arm_unseen_tick(&mut self, cx: &mut Cx) {
        if self.unseen_timer.is_empty() { self.unseen_timer = cx.start_timeout(UNSEEN_TICK.as_secs_f64()); }
    }

    pub(super) fn bind_panels(&mut self, cx: &mut Cx) {
        self.has_controls_drawer = !self.panel.widget(cx, ids!(controls_drawer)).is_empty();
        self.has_settings_modal = !self.panel.widget(cx, ids!(settings_modal)).is_empty();
        self.has_logic_pane = !self.panel.widget(cx, ids!(logic_plot)).is_empty();
        self.panel.widget(cx, ids!(data_log_open)).set_visible(cx, cfg!(target_os = "macos"));
        self.has_reset_confirm = !self.panel.widget(cx, ids!(reset_confirm)).is_empty();
        self.has_channel_tabs = !self.panel.widget(cx, ids!(tab_ch1)).is_empty();
        self.panel.widget(cx, ids!(desktop_navigation_hint)).set_visible(cx, matches!(cx.os_type(), OsType::Macos | OsType::Windows | OsType::LinuxWindow(_) | OsType::Web(_)));
        self.preview_tiles = PREVIEWS.iter().map(|id| self.panel.widget(cx, &[*id])).filter(|w| !w.is_empty()).collect();
        self.preview_layer = self.panel.widget(cx, ids!(preview_layer));
        if let Some(mut layer) = self.preview_layer.borrow_mut::<plot::DsoPreviewLayer>() {
            layer.bind(&self.preview_tiles);
        }
    }

    pub(super) fn swap_layout(&mut self, cx: &mut Cx) {
        if let Some(panel) = inst(cx).pending_layout.take() {
            inst(cx).network.layout_changed();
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
            self.shown_panes = None;
            self.settings_swipe = None;
            self.channel_page = ChannelPage::Main;
            self.scope_stage = None;
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                plot.set_stage_active(false);
            }
            self.bench = Default::default();
            self.ascii = Default::default();
            if draws_mac_caption(cx) {
                self.panel.widget(cx, ids!(mac_lights_space)).set_visible(cx, true);
                let handle = self.panel.widget(cx, ids!(caption_handle));
                let region = (!handle.is_empty()).then(|| (handle, Vec::new()));
                self.ui.window(cx, ids!(main_window)).set_drag_region(cx, region);
            }
            inst(cx).dirty = true;
            self.drawn_waveforms = Default::default();
            self.drawn_fps = None;
            self.drawn_channels = None;
            self.drawn_spectrum_result = [None; 4];
            self.ui.redraw(cx);
        }
    }

    pub(super) fn pane_accepts_input(&self, cx: &mut Cx, pos: Vec2d) -> bool {
        if inst(cx).raw.source.is_some() { return false; }
        if inst(cx).desk.on && !self.bench_accepts(cx, pos) { return false; }
        if self.ascii_place(cx).is_some_and(|card| card.contains(pos)) { return false; }
        if let Some(stage) = self.scope_shown {
            if !stage.contains(pos) { return false; }
        } else if self.has_settings_modal && !inst(cx).desk.on && (!inst(cx).focus || self.settings_motion.amount > 0.0) {
            return false;
        }
        if inst(cx).usb_gadget.open && self.panel.widget(cx, ids!(usb_gadget_workspace)).area().rect(cx).contains(pos) {
            return false;
        }
        if draws_mac_caption(cx) && self.panel.widget(cx, ids!(caption_handle)).area().rect(cx).contains(pos) {
            return false;
        }
        if self.scope_stage.is_none() && !inst(cx).focus && self.panel.widget(cx, ids!(controls_drawer)).area().rect(cx).contains(pos) {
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
        // The bench lays the sheet beside the signals.
        let bench = inst(cx).desk.on;
        let size = if bench { self.place_sheet(cx) } else { self.ui.window(cx, ids!(main_window)).get_inner_size(cx) };
        let motion = &mut self.settings_motion;
        let resized = size != motion.window_size;
        let transparency = inst(cx).appearance.transparency;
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
            if !self.custom_layout && !bench { self.panel.widget(cx, ids!(scope_scene)).set_visible(cx, true); }
            return;
        }
        motion.transparency = Some(transparency);
        if !self.custom_layout && !bench {
            self.panel.widget(cx, ids!(scope_scene)).set_visible(cx, motion.amount < 1.0 || transparency != 0 || self.scope_stage.is_some());
        }
        let w = size.x - 28.0;
        if resized {
            motion.window_size = size;
            for (id, min_width) in [(ids!(settings_quickbar), 890.), (ids!(views_strip), 760.), (ids!(pane_strip), 690.), (ids!(time_controls), 480.), (ids!(display_shortcuts), 560.),
                (ids!(network_main), 690.), (ids!(replay_columns), 690.), (ids!(web_lan_row), 400.), (ids!(web_link_row), 400.), (ids!(pair_qr), 400.)] {
                if let Some(mut body) = self.panel.view(cx, id).borrow_mut() {
                    body.layout.flow = if w < min_width { Flow::Down } else { Flow::right() };
                }
            }
            for (id, min_width) in [(ids!(settings_columns), 900.), (ids!(view_tools), 820.), (ids!(logic_pods), 540.), (ids!(trigger_main), 900.),
                (ids!(system_setup), 928.), (ids!(acquisition_settings), 820.), (ids!(screen_controls), 820.), (ids!(wave_controls), 900.),
                (ids!(usb_cards), 780.), (ids!(remote_cards), 820.), (ids!(wifi_panel), 690.)] {
                stack_cards(&self.panel.view(cx, id), w < min_width);
            }
            self.lay_out_wifi(cx, w < 690.);
            stack_tiles(&self.panel.view(cx, ids!(gallery)), w < 560.);
            // The desktop sheet has 452 points inside its margins.
            let narrow = w < 450.;
            for id in FOLDING_ROWS { fold_row(cx, &self.panel.view(cx, &[id]), narrow, finger_height()); }
            fold_row(cx, &self.panel.view(cx, ids!(logic_header)), w < 780., Size::Fixed(52.));
            // Six tabs in one row are too tight in that sheet.
            fold_themes(&self.panel.view(cx, ids!(theme_controls)), w < 470.);
            self.panel.ui(cx).show(id!(link_name), w >= 500.).show(id!(pane_strip_name), w >= 690.);
            if self.has_channel_tabs { self.lay_out_tabs(cx, w); }
            contents.redraw(cx);
        }
        let phase = [self.settings_motion.amount as f32];
        if let Some((pass, _)) = contents.borrow().and_then(|v| v.texture_cache_ids()) {
            if cx.passes[pass].debug_name.is_empty() { cx.passes[pass].debug_name.push_str("DSO settings"); }
        }
        flat.set_uniform(cx, id!(phase), &phase);
        // Preserve the opacity control's endpoints and keep the middle readable over bright traces.
        let t = f32::from(transparency) / 100.0;
        flat.set_uniform(cx, id!(opaque), &[1.0 - t * t]);
        contents.set_uniform(cx, id!(phase), &phase);
        if flat.is_empty() { self.panel.view(cx, ids!(settings_scrim)).set_uniform(cx, id!(phase), &phase); }
        if let Some(view) = modal.borrow() {
            view.redraw_self(cx);
        };
    }

    /// The pages and inputs in one row, or the inputs in a strip under the pages. The strip
    /// scrolls where its tiles would become too narrow for a finger. The sheet of the bench, which
    /// holds four of them, has LA and USB in a row below.
    fn lay_out_tabs(&mut self, cx: &mut Cx, w: f64) {
        const GAP: f64 = 6.;
        const PAGES: f64 = 48.;
        const INPUTS: f64 = 50.;
        const TILE: f64 = 108.;
        let two_rows = w < 890.;
        let scrolls = w < 6. * TILE + 5. * GAP;
        let height = if two_rows { INPUTS } else { 56. };
        let stacked = scrolls && inst(cx).desk.on && w >= 4. * TILE + 3. * GAP;
        let scrolls = scrolls && !stacked;
        if let Some(mut tabs) = self.panel.view(cx, ids!(settings_tabs)).borrow_mut() {
            tabs.layout.flow = if two_rows { Flow::Overlay } else { Flow::right() };
        }
        let page = if two_rows { ((w - 54. - 3. * GAP) / 3.).floor() } else { 74. };
        self.panel.view(cx, ids!(views_page)).set_walk(cx, Walk::fixed(page, if two_rows { PAGES } else { 56. }));
        self.panel.view(cx, ids!(global_actions)).set_walk(cx, if two_rows {
            Walk { margin: Inset { left: page + GAP, ..Default::default() }, height: Size::Fixed(PAGES), ..Walk::fill() }
        } else { Walk::fixed(220., height) });
        let strip = self.panel.view(cx, ids!(input_strip));
        strip.set_walk(cx, Walk { margin: Inset { top: if two_rows { PAGES + GAP } else { 0. }, ..Default::default() },
            height: Size::Fixed(if stacked { 2. * height + GAP } else { height }), ..Walk::fill() });
        if let Some(mut strip) = strip.borrow_mut() { strip.layout.flow = if stacked { Flow::Overlay } else { Flow::right() }; }
        if !scrolls { strip.set_scroll_pos(cx, dvec2(0., 0.)); }
        for (id, wide) in [(ids!(input_pair1), Size::fill()), (ids!(input_pair2), Size::fill()),
            (ids!(input_pair3), if two_rows { Size::fill() } else { Size::Fixed(220.) })] {
            let width = if scrolls { Size::Fixed(2. * TILE + GAP) } else { wide };
            self.panel.view(cx, id).set_walk(cx, Walk { width, height: Size::Fixed(height), ..Walk::fill() });
        }
        if stacked {
            let pair = ((w - GAP) / 2.).floor();
            for (id, left, top, width) in [(ids!(input_pair1), 0., 0., pair), (ids!(input_pair2), pair + GAP, 0., pair), (ids!(input_pair3), 0., height + GAP, w)] {
                self.panel.view(cx, id).set_walk(cx, Walk { margin: Inset { left, top, ..Default::default() }, ..Walk::fixed(width, height) });
            }
        }
    }

    /// Brings the tile of the open input into the strip.
    fn reveal_input(&mut self, cx: &mut Cx, tile: LiveId) {
        let strip = self.panel.view(cx, ids!(input_strip));
        let (tile, seen) = (self.panel.widget(cx, &[tile]).area().rect(cx), strip.area().rect(cx));
        let Some(ext) = strip.scroll_extent().filter(|ext| ext.max().x > 0.5 && tile.size.x > 0.) else { return; };
        let (left, right) = (tile.pos.x - seen.pos.x, tile.pos.x + tile.size.x - seen.pos.x - seen.size.x);
        let by = if left < 0. { left } else if right > 0. { right } else { return; };
        strip.set_scroll_pos(cx, dvec2((ext.pos.x + by).clamp(0., ext.max().x), 0.));
    }

    /// Lays the live scope into the Views page, and gives it the whole screen again elsewhere.
    fn place_scope(&mut self, cx: &mut Cx) {
        if self.custom_layout { return; }
        let bench = inst(cx).desk.on;
        let s = inst(cx);
        let open = !bench && self.has_settings_modal && !s.focus && !s.confirm_default && !s.fixture.open && s.raw.source.is_none()
            && self.settings_page(s) == Page::Views;
        let stage = open.then(|| {
            let stage = self.panel.view(cx, ids!(settings_stage));
            // Its place is known once the page has been drawn.
            stage.visible().then(|| stage.area().rect(cx)).filter(|r| r.size.x > 8.0 && r.size.y > 8.0)
        }).flatten().map(|r| Rect { pos: r.pos + dvec2(1., 1.), size: r.size - dvec2(2., 2.) });
        // The page scrolls where it is higher than the window. The scope keeps its size, and shows
        // through the part of its stage that is on the page.
        let shown = (!bench).then(|| stage.map(|r| {
            let page = self.panel.view(cx, ids!(settings_views)).area().rect(cx);
            r.clip((page.pos, page.pos + page.size))
        })).flatten();
        let stage = if bench { self.bench_stage(cx) } else { stage };
        if (stage, shown) == (self.scope_stage, self.scope_shown) { return; }
        let same_size = self.scope_stage.map(|r| r.size) == stage.map(|r| r.size);
        self.scope_stage = stage;
        self.scope_shown = shown;
        let origin = self.panel.widget(cx, ids!(instrument_workspace)).area().rect(cx).pos;
        let mut scope = Walk::fill();
        let mut hole = [0.; 4];
        if let Some(r) = stage {
            let at = r.pos - origin;
            scope = Walk { margin: Inset { left: at.x, top: at.y, right: 0., bottom: 0. }, ..Walk::fixed(r.size.x, r.size.y) };
        }
        if let Some(r) = shown.filter(|r| r.size.y > 0.) {
            let at = r.pos - origin;
            hole = [at.x as f32, at.y as f32, r.size.x as f32, r.size.y as f32];
        }
        let scene = self.panel.view(cx, ids!(scope_scene));
        scene.set_walk(cx, scope);
        let covered = stage.is_none() && self.settings_motion.amount == 1.0 && self.settings_motion.transparency == Some(0);
        scene.set_visible(cx, if bench { stage.is_some() } else { !covered });
        let flat = self.panel.view(cx, ids!(settings_flat_backdrop));
        flat.set_uniform(cx, id!(stage), &hole);
        flat.redraw(cx);
        if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
            plot.set_stage_active(stage.is_some());
            plot.cancel_swipe(cx);
        }
        // A page that only scrolled leaves every reading as it was.
        if !same_size { edit(cx); }
    }

    /// Runs at every event.
    pub(super) fn sync_display_lease(&mut self, cx: &mut Cx) {
        if cfg!(makepad_os) { self.arm_unseen_tick(cx); }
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
            let view = inst(cx);
            let share = view.viewer && !view.desk.on && view.screen_sync_enabled && view.focus && !view.network.open
                && !view.replay.open && !view.fixture.open && !view.audio.open && !view.usb_gadget.open && !view.ascii_card.open
                && self.settings_motion.amount == 0.0;
            held || (view.viewer && worker_display::held(share))
        };
        if held == inst(cx).panel_render_held { return; }
        let state = inst(cx);
        state.panel_render_held = held;
        state.presentation_sample = None;
        state.display_fps = 0.;
        state.dirty = true;
        if held {
            self.display_service_timer = cx.start_timeout(HELD_TICK.as_secs_f64());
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
        let state = inst(cx);
        state.finish_download();
        state.finish_event_work();
        state.dirty |= state.fra.poll();
        state.dirty |= state.bus.drain();
        state.watch_compared_spectra();
        if let Some(capture) = &state.capture { state.accept_snapshot(capture.latest()); }
        state.publish_without_capture();
        if state.audio.open {
            let frames = state.acquired_frames();
            let pool = cx.task_pool();
            let audio = &mut inst(cx).audio;
            audio.worker.poll(&pool, &frames, audio.reference);
        }
        self.tick_fixture(cx);
        self.tick_grid_meters(cx);
        self.tick_replay(cx);
        self.tick_network(cx);
        let menu_open = !inst(cx).focus;
        self.tick_logic(cx, false, menu_open, false);
        // The host keeps its device; whatever was held on it is let go.
        let usb = &mut inst(cx).usb_gadget;
        usb.set_reachable(false);
        usb.service();
        let rests = !display_lease::awaiting_ack() && inst(cx).at_rest();
        self.display_service_timer = cx.start_timeout(if rests { UNSEEN_TICK } else { HELD_TICK }.as_secs_f64());
    }

    /// The channel the settings pages show. The Views page follows the pane last touched.
    pub(super) fn edited_channel(&self, s: &Instrument) -> Channel {
        if self.has_channel_tabs && !self.settings_views { self.settings_channel.unwrap_or(Channel::Ch1) } else { s.selected_channel() }
    }

    pub(super) fn tick(&mut self, cx: &mut Cx, force: bool) {
        // A display that starts to show the scope has no picture of it yet.
        if inst(cx).follow_display() { self.ui.redraw(cx); }
        self.sync_desktop(cx);
        self.sync_screen(cx);
        self.tick_network(cx);
        self.tick_wifi(cx);
        if force || inst(cx).dirty { self.load_visible_panels(cx); }
        self.sync_theme(cx);
        if self.has_settings_modal && !inst(cx).focus { self.sync_settings_overflow(cx); }
        inst(cx).finish_download();
        inst(cx).finish_event_work();
        if let Some(capture) = &inst(cx).capture { capture.step_spectra(); }
        let state=inst(cx); state.dirty |= state.fra.poll();
        #[cfg(target_os = "macos")]
        self.logger.tick(cx, &self.ui, &self.panel);
        self.tick_screenshot(cx);
        self.service_usb(cx);
        self.tick_ascii(cx);
        if self.tick_audio(cx) {
            inst(cx).watch_compared_spectra();
            return;
        }
        let state = inst(cx);
        if std::mem::take(&mut state.needs_display_clear) {
            for widget in std::iter::once(self.panel.widget(cx, ids!(plot))).chain(self.preview_tiles.iter().cloned()) {
                if let Some(mut plot) = widget.borrow_mut::<plot::DsoPlot>() {
                    for ch in CHANNELS { plot.clear_channel(ch.index()); }
                }
                widget.redraw(cx);
            }
        }
        let has_meter_workspace = inst(cx).fixture.open && !self.panel.widget(cx, ids!(fixture_workspace)).is_empty();
        let state = inst(cx);
        let open = !state.focus && !(has_meter_workspace && state.fixture.open);
        self.tick_settings_modal(cx, open);
        self.place_scope(cx);
        let state = inst(cx);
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
        let state = inst(cx);
        state.update_gizmos();
        let f = state.frame();
        let ch = self.edited_channel(state);
        if self.channel_page == ChannelPage::Statistics { state.start_statistics(ch); }
        let mode = state.channel_modes[ch.index()];
        let edit_meter = state.channel_meters[ch.index()];
        let active_channel = state.active_channel();
        let confirmed_enabled = state.snapshot.as_ref().and_then(|s| s.channel_enabled);
        let enabled = confirmed_enabled.unwrap_or([false; 4]);
        let channels_changed = self.drawn_channels != Some((confirmed_enabled, active_channel));
        let layout = state.shown_layout();
        let frames = state.plot_frames();
        let enabled_mask = enabled.iter().enumerate().fold(0u8, |mask, (i, &on)| mask | (u8::from(on) << i));
        let pane_presets = CHANNELS.map(|ch| {
            let primary = state.pane_primary(state.group_mask(ch) & enabled_mask);
            state.preset(CHANNELS[primary])
        });
        let overlay_fft = CHANNELS.map(|ch| state.shown_overlay(ch, PaneOverlay::Fft));
        let sliding = state.screen_slide.filter(|slide| slide.position != 0);
        let mut comparison_stamp = [None; 4];
        for (i, pane) in pane_presets.iter().enumerate() {
            let incoming = sliding.filter(|slide| state.group_mask(CHANNELS[i]) & (1 << slide.channel) != 0)
                .map(|slide| state.swipe_neighbor(CHANNELS[usize::from(slide.channel)], slide.position < 0));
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
        let strip = self.shows_spectrum_strip(state);
        let spectrum_result = std::array::from_fn(|i| {
            if strip || overlay_fft[i] || matches!(pane_presets[i], Preset::Wave(m) if m.is_spectrum()) {
                state.spectrum_for(frames[i].as_deref()?).map(|s| s.result_id)
            } else { None }
        });
        let waveform = std::array::from_fn(|i| frames[i].as_ref().map(|f| WaveformView::of(f, match pane_overlays::member_preset(state.preset(CHANNELS[i]), pane_presets[i]) {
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
        state.publish_without_capture();
        let active_meter = state.meter();
        let meter = active_meter && !native_plot && enabled.iter().filter(|v| **v).count() <= 1;
        let focus = state.focus;
        let touch_locked = state.touch_locked;
        let spectrum_view = state.spectrum_view(ch);
        let waterfall = mode.is_3d() || (mode == RenderMode::Spectrum && spectrum_view != plot::SpectrumView::Trace);
        let page = self.settings_page(state);
        let below = self.settings_below(state);
        let system_page = self.has_channel_tabs && page == Page::System;
        let logic_page = self.has_channel_tabs && page == Page::Logic;
        let views_page = self.has_channel_tabs && page == Page::Views;
        let usb_page = self.has_channel_tabs && page == Page::Usb;
        let confirming = state.confirm_default && !focus && self.has_reset_confirm;
        let channel_page = !state.trigger_menu && !system_page && !logic_page && !views_page && !usb_page && !confirming;
        let fra_open=state.fra.open;let fixture_open=state.fixture.open;
        let full_meter = has_meter_workspace && fixture_open;
        let views_open = channel_page && self.channel_page == ChannelPage::Main;
        let fps_visible = state.show_fps && focus && !state.desk.on && !full_meter && state.raw.source.is_none();
        let generator_open = state.generator_open;
        let replay_open = state.replay.open;
        let network_open=state.network.open;
        let generator = state.snapshot.as_ref().and_then(|s|s.setup.generator);
        let menu = state.trigger_menu;
        let trigger = state.trigger();
        let options = state.snapshot.as_ref().map_or_else(Default::default, |s| s.setup.options[ch.index()]);
        let options_changed = self.shown_options != Some((ch, options));
        self.shown_options = Some((ch, options));
        let dirty = std::mem::take(&mut state.dirty) || force || channels_changed || options_changed;
        let panes = self.panes(cx, enabled_mask != 0, fps_visible);
        let dirty = dirty || self.shown_panes != Some(panes);
        let state = inst(cx);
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
            self.panel.widget(cx, ids!(fps_badge)).set_visible(cx, fps_visible);
            // The scope has the whole screen; a double tap opens Settings. A drawer needs its way back.
            let closes_drawer = !focus && !self.has_settings_modal && inst(cx).raw.source.is_none();
            self.panel.widget(cx, ids!(controls_toggle)).set_visible(cx, closes_drawer);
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
        }
        if dirty {
            self.sync_raw_controls(cx);
            self.show_panes(cx, panes);
            let voltage = full_meter && inst(cx).fixture.voltage_input.is_some();
            self.panel.ui(cx)
                .show(id!(fixture_workspace), full_meter)
                .show(id!(instrument_workspace), !full_meter)
                .show(id!(fixture_panel), full_meter || system_page && fixture_open && !confirming)
                .show(id!(fixture_history), voltage)
                .show(id!(scope_panel), panes.traces && !meter)
                .show(id!(dc_summary), !meter)
                .show(id!(meter_panel), meter);
        }
        if dirty && (!focus || self.custom_layout) && !full_meter {
            self.sync_appearance(cx);
            let state = inst(cx);
            let depth = state.waterfall_depth;
            let groups = state.view_groups;
            let zoomed = state.wave_zoom;
            let phase_axes = state.phase_inputs[ch.index()];
            let show_peaks = state.fft_markers[ch.index()];
            let comparison = state.fft_comparison[ch.index()];
            let set = state.swipe_sets[ch.index()];
            let view = state.preset(ch);
            let running = state.trigger().map(|t| (t.status != TriggerStatus::Stopped, t.sweep == TriggerSweep::Single));
            let pen = state.trace_weight;
            let pane_chips = PaneChips::of(state, ch);
            let ascii = state.ascii_open();
            let ui = &mut self.panel.ui(cx);
            ui.show(id!(reset_confirm), confirming)
                .show(id!(logic_inputs), !self.settings_bus)
                .show(id!(bus_panel), self.settings_bus)
                .show(id!(logic_settings), logic_page && !confirming)
                .active(id!(wave_zoom), zoomed)
                .active(id!(views_ascii), ascii).active(id!(ascii_toggle), ascii).active(id!(bus_ascii), ascii)
                .text(id!(touch_lock_toggle), if touch_locked { "Unlock touch" } else { "Lock touch" })
                .show(id!(render_settings), !meter)
                .show(id!(depth_controls), waterfall && !edit_meter)
                .choose(&LAYOUT_KEYS, Some(layout));
            if views_page { show_pane_chips(ui, ch, &pane_chips); }
            for (id, weight) in WEIGHT_KEYS { ui.active(id, (weight-pen).abs()<0.01); }
            ui.show(id!(settings_subpage_bar), below.is_some() && !confirming)
                .show(id!(settings_views), views_page && !confirming)
                .show(id!(usb_settings), usb_page && !confirming)
                .active(id!(views_tab), views_page)
                .active(id!(quick_run), running.is_some_and(|(on, single)| on && !single))
                .active(id!(quick_stop), running.is_some_and(|(on, _)| !on))
                .active(id!(quick_single), running.is_some_and(|(on, single)| on && single))
                .active(id!(acq_run), running.is_some_and(|(on, single)| on && !single))
                .active(id!(acq_stop), running.is_some_and(|(on, _)| !on))
                .active(id!(acq_single), running.is_some_and(|(on, single)| on && single));
            if let Some((back, title)) = below {
                ui.text(id!(settings_back), format_args!("← {back}")).text(id!(settings_page_title), title);
            }
            show_input_tab(ui, id!(tab_logic), id!(logic_tile), id!(enable_logic), logic_page);
            show_input_tab(ui, id!(tab_usb), id!(usb_tile), id!(enable_usb), usb_page);
            if views_page { show_swipe_set(ui, ch, &set, view, self.settings_motion.window_size.x < 620.); }
            if views_open { show_gallery(ui, &set, view); }
            if !self.has_settings_modal { ui.show(id!(controls_drawer), !focus); }
            if !focus {
                let mut show_group = false;
                let group_target = if self.has_channel_tabs { Some(ch).filter(|c| enabled[c.index()]) } else { active_channel };
                if let Some(ch) = group_target {
                    let group = groups[ch.index()];
                    let members = CHANNELS.into_iter().filter(|member| groups[member.index()] == group);
                    let merged = members.clone().count() > 1;
                    show_group = merged;
                    let others = (0..4).any(|i| enabled[i] && groups[i] != group);
                    ui.text(id!(pane_note), if merged || others { "Channels in one pane share its grid." }
                        else { "Turn on another channel to merge it into this pane." });
                    ui.text(id!(unmerge_channel), format_args!("Separate CH{}", ch.number()))
                        .show(id!(unmerge_channel), show_group)
                        .text(id!(pane_members), fmt::from_fn(|f| members.clone().enumerate().try_for_each(|(i, member)| {
                            write!(f, "{}CH{}", if i == 0 { "" } else { " + " }, member.number())
                        })));
                    for (i, id) in MERGE_KEYS.into_iter().enumerate() {
                        let available = enabled[i] && groups[i] != group;
                        ui.show(id, available);
                        show_group |= available;
                    }
                } else if self.has_channel_tabs {
                    ui.text(id!(pane_members), format_args!("CH{} is off", ch.number()))
                        .text(id!(pane_note), "Turn the channel on to merge it with another.")
                        .show(id!(unmerge_channel), false);
                    for id in MERGE_KEYS { ui.show(id, false); }
                }
                ui.show(id!(group_controls), show_group);
            }
            if channel_page && (self.custom_layout || views_open) {
                ui.choose(&BANDWIDTH_KEYS, options.bandwidth);
                // Limits set elsewhere have no key here: the row names them.
                let band = options.bandwidth.filter(|v| BANDWIDTH_KEYS.iter().all(|(_, key)| key != v));
                ui.text(id!(bandwidth_label), fmt::from_fn(|f| match &band { Some(b) => write!(f, "{}", b.label()), None => f.write_str("Bandwidth") }));
            }
            let wave = channel_page && !edit_meter;
            let has_width = wave && matches!(mode, RenderMode::Trace | RenderMode::Phosphor);
            ui.show(id!(channel_trace_width), has_width)
                .text(id!(tools_view), format_args!("CH{} · {}", ch.number(), view.label()))
                .show(id!(tools_none), !has_width && !edit_meter && !mode.is_spectrum() && !waterfall && mode != RenderMode::Phase);
            for id in [id!(channel_trace_width), id!(plot_trace_width)] {
                if ui.at(id).as_slider().value().is_some_and(|width| width != pen) { ui.value(id, pen); }
            }
            const FFT_STYLE_KEYS: [(LiveId, plot::SpectrumView); 3] = [
                (id!(fft_style_2d), plot::SpectrumView::Trace),
                (id!(fft_style_surface), plot::SpectrumView::Surface),
                (id!(fft_style_waterfall), plot::SpectrumView::Waterfall),
            ];
            ui.show(id!(fft_marker_controls), wave && mode.is_spectrum())
                .show(id!(fft_style_row), mode == RenderMode::Spectrum)
                .choose(&FFT_STYLE_KEYS, Some(spectrum_view))
                .active(id!(fft_marker_toggle), show_peaks)
                .text(id!(fft_marker_toggle), if show_peaks { "Peak markers   On" } else { "Peak markers   Off" })
                .active(id!(fft_compare_mode), comparison != spectrum::CompareMode::Live)
                .text(id!(fft_compare_mode), format_args!("FFT trace   {}", comparison.label()));
            if wave && mode == RenderMode::Phase {
                for (keys, source) in PHASE_SOURCE_KEYS.iter().zip(phase_axes) {
                    for (id, ch) in keys.iter().zip(CHANNELS) { ui.active(*id, ch == source); }
                }
            }
            for (i, (tab, tile)) in EDIT_TABS.into_iter().zip(EDIT_TILES).enumerate() {
                show_input_tab(ui, tab, tile, CHANNEL_KEYS[i].0, channel_page && ch.index() == i);
            }
            let open_tile = match page {
                Page::Channel(ch) => Some(EDIT_TILES[ch.index()]),
                Page::Logic => Some(id!(logic_tile)),
                Page::Usb => Some(id!(usb_tile)),
                _ => None,
            };
            if self.revealed_tile != open_tile {
                self.revealed_tile = open_tile;
                if let Some(tile) = open_tile { self.reveal_input(cx, tile); }
            }
            let ui = &mut self.panel.ui(cx);
            let system = system_page && !confirming;
            let home = !fra_open && !generator_open && !fixture_open && !replay_open && !network_open;
            ui.choose(&RENDER_CHOICES, (!edit_meter).then_some(mode))
                .active(id!(mode_meter), edit_meter)
                .text(id!(depth_label), format_args!("3D depth   {:.0}%", depth * 100.0))
                .show(id!(preview_example_note), confirmed_enabled.is_some_and(|mask| !mask[ch.index()]))
                .text(id!(editor_title), format_args!("CH{} views", ch.number()))
                .active(id!(system_tab), system_page)
                .active(id!(scope_tab), !active_meter)
                .active(id!(meter_tab), active_meter)
                .active(id!(trigger_tab), menu)
                .show(id!(drawer_settings), channel_page)
                .show(id!(settings_body_row), !confirming)
                .show(id!(settings_columns), self.channel_page == ChannelPage::Main)
                .show(id!(view_tools), self.channel_page == ChannelPage::Tools)
                .show(id!(timing_panel), self.channel_page == ChannelPage::Measurements)
                .show(id!(statistics_panel), self.channel_page == ChannelPage::Statistics)
                .show(id!(system_panel), system && home)
                .show(id!(network_panel), system && network_open)
                .show(id!(replay_panel), system && replay_open)
                .show(id!(fra_panel), system && fra_open)
                .show(id!(generator_panel), system && generator_open)
                .show(id!(fixture_meter_open), channel_page && edit_meter)
                .show(id!(trigger_panel), menu && !confirming);
        }
        if usb_page && (dirty || self.last_labels.is_none_or(|t| t.elapsed() >= Duration::from_millis(150))) { self.show_usb_settings(cx); }
        self.show_usb(cx, panes);
        self.show_usb_strips(cx);
        let selection = trigger.map(|t| (t.sweep, t.source, t.slope));
        if menu && (dirty || selection != self.trigger_selection) {
            self.trigger_selection = selection;
            let ui = &mut self.panel.ui(cx);
            for (id, command) in TRIGGER_CHOICES {
                let selected = trigger.is_some_and(|t| match command {
                    Control::TriggerSweep(v) => v == t.sweep,
                    Control::TriggerSource(v) => t.source == TriggerSource::Channel(v),
                    Control::TriggerSlope(v) => v == t.slope,
                    _ => false,
                });
                ui.active(id, selected);
            }
        }
        // Repeated reads of one acquisition add nothing to either history.
        // Time-dependent shaders keep animating with the cached draw list.
        if (dirty || channels_changed) && !focus {
            let usb = inst(cx).usb_gadget.open;
            show_input_switch(cx, &self.panel, id!(enable_usb), Some(usb));
            for (i, (toggle, select)) in CHANNEL_KEYS.into_iter().enumerate() {
                if self.has_channel_tabs {
                    show_input_switch(cx, &self.panel, toggle, confirmed_enabled.map(|mask| mask[i]));
                } else {
                    self.panel.ui(cx).active(toggle, enabled[i]);
                }
                self.panel.ui(cx).active(select, active_channel == Some(CHANNELS[i]));
            }
        }
        self.drawn_channels = Some((confirmed_enabled, active_channel));
        let samples_changed = waveform != self.drawn_waveforms || spectrum_result != self.drawn_spectrum_result;
        let covered = !self.custom_layout && self.has_settings_modal && self.settings_motion.amount == 1.0 && self.settings_motion.transparency == Some(0) && self.scope_stage.is_none();
        if moving || scroll_meter || channels_changed || samples_changed || comparison_stamp != self.drawn_comparison || dirty || empty_status_changed {
            if !meter && !full_meter && !covered { self.panel.widget(cx, ids!(plot)).redraw(cx); }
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
        let gallery = views_open
            && (!focus || self.settings_motion.amount > 0.0) && !full_meter;
        if let Some(mut layer) = self.preview_layer.borrow_mut::<plot::DsoPreviewLayer>() {
            if layer.sync(cx, gallery, ch, self.settings_motion.amount as f32, dirty || channels_changed) {
                layer.redraw(cx);
            }
        } else if gallery && (dirty || samples_changed) {
            for tile in &self.preview_tiles {
                if let Some(mut p) = tile.borrow_mut::<plot::DsoPlot>() { p.set_preview_channel(ch); }
                tile.redraw(cx);
            }
        }
        self.tick_spectra(cx, enabled, pane_presets, moving, gallery.then_some(ch));
        self.tick_logic(cx, logic_page, !focus, dirty || channels_changed);
        self.tick_desktop(cx, dirty);
        if focus && !meter && (self.has_controls_drawer || !self.custom_layout) { return; }
        // Update text independently from the waveform refresh cadence.
        if !(dirty || self.last_labels.is_none_or(|t| t.elapsed() >= Duration::from_millis(150))) { return; }
        self.last_labels = Some(Instant::now());
        let panel = &self.panel;
        let f = f.as_deref();
        let horizontal = inst(cx).snapshot.as_ref().and_then(|s| s.setup.horizontal)
            .or_else(|| f.map(|f| (f.seconds_per_div, f.delay_seconds)));
        sync_label(cx, panel, ids!(time_div), |_| OrDash(horizontal.map(|(scale, _)| Quantity::seconds(scale, 2))));
        sync_label(cx, panel, ids!(delay_value), |_| OrDash(horizontal.map(|(_, delay)| Quantity::seconds(delay, 3))));
        sync_label(cx, panel, ids!(ethernet_ip), |cx| {
            let state = inst(cx);
            let ip = state.snapshot.as_ref().and_then(|s| s.ethernet_ip).or_else(|| state.network.verified_ipv4());
            fmt::from_fn(move |f| match ip { Some(ip) => ip.fmt(f), None => f.write_str("Unavailable") })
        });
        write_label(cx, panel, ids!(link_state), |cx, line| {
            line.push_str(self.last_error.as_ref().filter(|(t, _)| t.elapsed().as_secs() < 4)
                .map_or_else(|| inst(cx).status(), |(_, err)| err));
        });
        if views_page && !self.custom_layout { return; }
        let shown = |cx: &Cx, path: &[LiveId]| visible_in_panel(cx, panel, &panel.widget(cx, path));
        let reading = |i: usize| frames[i].as_deref().filter(|f| !f.synthetic_warmup);
        let dc_labels = |cx: &mut Cx, digits: &[LiveId], note: &[LiveId], frame: Option<&Frame>| {
            if shown(cx, digits) || shown(cx, note) {
                let (value, detail) = dc_readout(frame);
                sync_label(cx, panel, digits, |_| OrDash(value));
                sync_label(cx, panel, note, |_| detail);
            }
        };
        // Optional custom-panel readout pinned to CH1 across front-panel selection changes.
        dc_labels(cx, ids!(ch1_dc_digits), ids!(ch1_dc_note), reading(0));
        if logic_page && self.settings_bus && shown(cx, ids!(bus_panel)) { self.show_bus(cx); }
        if fixture_open && shown(cx, ids!(fixture_panel)) {
            self.show_fixture(cx);
            if shown(cx, ids!(fixture_history)) { panel.widget(cx, ids!(fixture_trend)).redraw(cx); }
        }
        if fra_open && shown(cx, ids!(fra_panel)) { self.show_fra(cx); }
        if replay_open && shown(cx, ids!(replay_panel)) { self.show_replay(cx); }
        if network_open && (shown(cx, ids!(network_panel)) || shown(cx, ids!(pair_stage))) { self.show_network(cx); }
        if generator_open && shown(cx, ids!(generator_panel)) { self.show_generator(cx, generator); }
        sync_label(cx, panel, ids!(cursor_label), |cx| {
            let state = inst(cx);
            let (channel, mode) = (state.selected_channel().number(), state.cursors.mode_name());
            fmt::from_fn(move |f| write!(f, "CH{channel} cursors  ·  {mode}"))
        });
        sync_label(cx, panel, ids!(history_label), |cx| {
            let record = inst(cx).history_record();
            fmt::from_fn(move |f| match record { Some(id) => write!(f, "Record {id}"), None => f.write_str("Live") })
        });
        let channel = fmt::from_fn(|f| match active_channel { Some(ch) => write!(f, "CH{}", ch.number()), None => f.write_str("INPUT") });
        sync_label(cx, panel, ids!(channel_tag), |_| &channel);
        sync_label(cx, panel, ids!(meter_channel), |_| fmt::from_fn(|f| write!(f, "{channel}  /  METER")));
        let trig_status = trigger.map(|t| t.status).or_else(|| f.map(|f| f.trigger_status));
        let free_running = trigger.is_some_and(|t| t.sweep == TriggerSweep::FreeRun && t.status != TriggerStatus::Stopped);
        sync_label(cx, panel, ids!(run_state), |_| match trig_status {
            Some(TriggerStatus::Stopped) => "STOP",
            Some(_) if free_running => "FREE RUN",
            Some(TriggerStatus::Waiting) => "WAIT",
            Some(_) => "RUN",
            None if confirmed_enabled.is_some() => "NO DATA",
            None => "OFFLINE",
        });
        if menu && shown(cx, ids!(trigger_panel)) {
            let family = cx.get_global_ref::<Instrument>().and_then(|s| s.snapshot.as_ref()).map_or_else(Default::default, |s| s.setup.trigger_family);
            self.show_trigger_family(cx, family);
            self.show_usb_trigger(cx);
            sync_label(cx, panel, ids!(trig_state), |_| if free_running { "FREE RUN" } else { trig_status.map(trigger_status_text).unwrap_or("NO READBACK") });
            sync_label(cx, panel, ids!(trig_source_label), |_| {
                let role = match family.family {
                    Some(trigger_family::Family::Delay) => "Input A",
                    Some(trigger_family::Family::SetupHold) => "Data",
                    _ => "Source",
                };
                fmt::from_fn(move |f| match trigger.map(|t| t.source) {
                    Some(TriggerSource::Digital(n)) => write!(f, "{role} D{n}"),
                    Some(TriggerSource::Reference(n)) => write!(f, "{role} REF{n}"),
                    Some(TriggerSource::Channel(_)) => f.write_str(role),
                    None => write!(f, "{role} —"),
                })
            });
            sync_label(cx, panel, ids!(trig_level), |_| {
                let level = trigger.map(|t| t.level_volts).or_else(|| f.map(|f| f.trigger_level));
                Quantity::amount(level.unwrap_or(f64::NAN), 3, MathUnit::Volts)
            });
        }
        dc_labels(cx, ids!(meter_digits), ids!(meter_note), f);
        let f = if self.has_channel_tabs && channel_page { reading(ch.index()) } else { f };
        if channel_page { self.show_signal(cx, ch, !edit_meter && mode == RenderMode::Phase); }
        if channel_page && self.channel_page == ChannelPage::Statistics && shown(cx, ids!(statistics_panel)) {
            self.show_statistics(cx, ch, enabled[ch.index()], f.is_some());
        }
        if channel_page && self.channel_page == ChannelPage::Measurements && shown(cx, ids!(timing_panel))
            && !self.show_gizmo_settings(cx, ch, f.is_some()) {
            let result = f.map(Frame::timing).unwrap_or(Err(if enabled[ch.index()] { "Waiting for waveform" } else { "Input off" }));
            let reading = result.ok();
            sync_label(cx, panel, ids!(timing_frequency), |_| OrDash(reading.map(|r| signal_frequency(r.frequency_hz, 4))));
            sync_label(cx, panel, ids!(timing_period), |_| OrDash(reading.map(|r| Quantity::seconds(r.period_seconds, 4))));
            sync_label(cx, panel, ids!(timing_duty), |_| OrDash(reading.map(|r| fmt::from_fn(move |f| write!(f, "{:.1} %", r.positive_duty_percent)))));
            sync_label(cx, panel, ids!(timing_note), |_| fmt::from_fn(|f| match result {
                Ok(r) => write!(f, "{}  ·  {} aperture  ·  {} complete cycles",
                    if r.source == "timed_raw" { "RAW samples" } else { "Display samples" }, Quantity::seconds(r.aperture_seconds, 4), r.cycles),
                Err(why) => f.write_str(why),
            }));
            sync_label(cx, panel, ids!(timing_voltage), |_| {
                let dc = OrDash(dc_readout(f).0);
                let vpp = OrDash(f.filter(|f| !f.clipped).map(|f| Quantity::amount(f.max_volts - f.min_volts, 4, f.unit)));
                fmt::from_fn(move |f| write!(f, "DC  {dc}     ·     Peak to peak  {vpp}"))
            });
        }
        dc_labels(cx, ids!(dc_digits), ids!(dc_note), f);
        let unit = inst(cx).unit(if self.has_channel_tabs { ch } else { active_channel.unwrap_or(ch) });
        let stat = |cx: &mut Cx, path: &[LiveId], value: Option<f64>| sync_label(cx, panel, path, |_| Quantity::amount(value.unwrap_or(f64::NAN), 3, unit));
        stat(cx, ids!(stat_min), f.map(|f| f.min_volts));
        stat(cx, ids!(stat_max), f.map(|f| f.max_volts));
        stat(cx, ids!(stat_p2p), f.map(|f| f.max_volts - f.min_volts));
        stat(cx, ids!(stat_rms), f.map(|f| f.rms_volts));
        let input_setup = if self.has_channel_tabs { inst(cx).channel_setup(ch) } else {
            f.map(|f| (f.volts_per_div, f.offset_volts, f.coupling))
        };
        sync_label(cx, panel, ids!(volts_div), |_| fmt::from_fn(|f| match input_setup {
            Some(v) => write!(f, "{}/div", Quantity::amount(v.0, 2, unit)),
            None => f.write_str("— /div"),
        }));
        sync_label(cx, panel, ids!(offset), |_| fmt::from_fn(|f| match input_setup {
            Some(v) => write!(f, "{}", Quantity::amount(v.1, 3, unit)),
            None => write!(f, "— {}", unit.symbol()),
        }));
        let coupling = input_setup.map(|v| v.2);
        if self.has_channel_tabs && channel_page && shown(cx, ids!(channel_input_page)) && (dirty || self.shown_coupling != Some((ch, coupling))) {
            sync_label(cx, panel, ids!(coupling_label), |_| if coupling == Some(Coupling::DC50) { "DC · 50 Ω" } else { "" });
            self.shown_coupling = Some((ch, coupling));
            panel.ui(cx).choose(&COUPLING_KEYS, coupling);
        }
        if views_open {
            sync_label(cx, panel, ids!(timing_open), |_| measurement_summary(f));
        }
        sync_label(cx, panel, ids!(sampling), |_| fmt::from_fn(|out| match f {
            Some(f) => write!(out, "{} POINTS", f.samples.len()),
            None => out.write_str("AWAITING DATA"),
        }));
        sync_label(cx, panel, ids!(sample_rate), |_| fmt::from_fn(|out| match f {
            Some(f) => write!(out, "ADC  {}", Quantity::new(f.adc_sample_rate_hz, 3, "Sa/s", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., "")])),
            None => Ok(()),
        }));
        sync_label(cx, panel, ids!(capture_rate), |_| fmt::from_fn(|out| match f {
            Some(f) => write!(out, "{display_fps:.1} display fps   ·   {:.1} HW frames/s   ·   {:.1} reads/s",
                f.hardware_fps, f.transfer_fps),
            None => Ok(()),
        }));
    }
}

/// The Measurements key of a channel names what the open page measures in full.
fn measurement_summary(frame: Option<&Frame>) -> impl Display + '_ {
    fmt::from_fn(move |out| {
        let Some(f) = frame else { return out.write_str("Measurements"); };
        match f.timing() {
            Ok(t) => write!(out, "{} · ", signal_frequency(t.frequency_hz, 3))?,
            Err(_) => out.write_str("Measure · ")?,
        }
        if f.clipped { out.write_str("clipped") } else { write!(out, "{}pp", Quantity::amount(f.max_volts - f.min_volts, 3, f.unit)) }
    })
}

/// A signal's frequency, which can be far below one hertz.
fn signal_frequency(hz: f64, digits: usize) -> Quantity<'static> {
    Quantity::new(hz, digits, "Hz", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (0.001, "m")])
}

/// Cards side by side fill the page; in a narrow window each is as high as its rows.
fn stack_cards(cards: &ViewRef, stacked: bool) {
    let Some(mut view) = cards.borrow_mut() else { return; };
    let flow = if stacked { Flow::Down } else { Flow::right() };
    if view.layout.flow == flow { return; }
    view.layout.flow = flow;
    // The rows of the logic pods are fewer, and share their page with a header.
    let least = if view.children.iter().any(|(id, _)| *id == id!(d8_card)) { 316. } else { 396. };
    let mut height = if stacked { Size::fit() } else { Size::fill() };
    if let Size::Fill { min, .. } = &mut height { *min = Some(least); }
    view.walk.height = height;
    for (_, card) in &view.children {
        if let Some(mut card) = card.borrow_mut::<View>() {
            card.walk.height = if stacked { Size::fit() } else { Size::fill() };
        }
    }
}

/// Rows whose two halves stand under each other on small screens.
const FOLDING_ROWS: [LiveId; 12] = [
    id!(fps_row), id!(sync_row), id!(tools_row1), id!(tools_row2), id!(tools_row3), id!(tools_row4), id!(tools_row5),
    id!(path_couplings), id!(trig_sweep_row), id!(trig_base_level), id!(path_holdoff_row), id!(input_links_row),
];

fn fold_row(cx: &mut Cx, row: &ViewRef, folded: bool, unfolded_height: Size) {
    let Some(mut row) = row.borrow_mut() else { return; };
    let flow = if folded { Flow::Down } else { Flow::right() };
    if row.layout.flow == flow { return; }
    row.layout.flow = flow;
    row.walk.height = if folded { Size::fit() } else { unfolded_height };
    let height = if folded { Size::Fixed(50.) } else { Size::fill() };
    for (_, part) in &row.children {
        if let Some(mut part) = part.borrow_mut::<View>() { part.walk.height = height; }
    }
    row.redraw(cx);
}

/// The height of a `Line`: rows share their card, and stay finger sized.
fn finger_height() -> Size {
    let mut height = Size::fill();
    if let Size::Fill { min, max, .. } = &mut height { (*min, *max) = (Some(50.), Some(120.)); }
    height
}

fn fold_themes(themes: &ViewRef, folded: bool) {
    let Some(mut themes) = themes.borrow_mut() else { return; };
    if folded == (themes.walk.height == Size::fit()) { return; }
    let height = |weight_of: Option<f64>, least: f64| {
        let mut height = if folded { Size::fit() } else { Size::fill() };
        if let Size::Fill { weight, min, .. } = &mut height {
            if let Some(of) = weight_of { *weight = of; }
            *min = Some(least);
        }
        height
    };
    themes.walk.height = height(Some(220.), 170.);
    for (id, part) in &themes.children {
        let Some(mut part) = part.borrow_mut::<View>() else { continue };
        if *id == id!(theme_cats) {
            part.layout.flow = if folded { Flow::Down } else { Flow::right() };
            continue;
        }
        part.walk.height = height(None, 122.);
        for (id, group) in &part.children {
            let Some(mut group) = group.borrow_mut::<View>() else { continue };
            // The five pairs of the classic themes turn into rows; two columns of two fit as they are.
            let turned = folded && *id == id!(theme_group_classic);
            group.layout.flow = if turned { Flow::Down } else { Flow::right() };
            group.walk.height = if folded { Size::fit() } else { Size::fill() };
            for (_, pair) in &group.children {
                let Some(mut pair) = pair.borrow_mut::<View>() else { continue };
                pair.layout.flow = if turned { Flow::right() } else { Flow::Down };
                pair.walk.height = if turned { Size::Fixed(58.) } else if folded { Size::Fixed(122.) } else { Size::fill() };
            }
        }
    }
}

/// The view tiles stand in pairs; a narrow window has one in each row, so that their names fit.
fn stack_tiles(gallery: &ViewRef, stacked: bool) {
    fn stack_row(row: &mut View, stacked: bool) {
        row.layout.flow = if stacked { Flow::Down } else { Flow::right() };
        row.walk.height = if stacked { Size::Fixed(116.) } else { Size::fill() };
    }
    let Some(mut gallery) = gallery.borrow_mut() else { return; };
    if stacked == (gallery.walk.height == Size::fit()) { return; }
    let mut height = if stacked { Size::fit() } else { Size::fill() };
    if let Size::Fill { min, .. } = &mut height { *min = Some(310.); }
    gallery.walk.height = height;
    for (id, group) in &gallery.children {
        let Some(mut group) = group.borrow_mut::<View>() else { continue };
        if *id == id!(gallery_spectra) { stack_row(&mut group, stacked); continue; }
        let mut height = if stacked { Size::fit() } else { Size::fill() };
        if let Size::Fill { weight, .. } = &mut height { *weight = 200.; }
        group.walk.height = height;
        for (_, row) in &group.children {
            if let Some(mut row) = row.borrow_mut::<View>() { stack_row(&mut row, stacked); }
        }
    }
}

pub(super) const SET_KEYS: [LiveId; 10] = [id!(set_1), id!(set_2), id!(set_3), id!(set_4), id!(set_5),
    id!(set_6), id!(set_7), id!(set_8), id!(set_9), id!(set_10)];

/// The strip under the live scope: the channel's views in swipe order.
fn show_swipe_set(ui: &mut Ui, ch: Channel, set: &SwipeSet, view: Preset, narrow: bool) {
    let views = set.views();
    // A narrow window has room for the view shown, between the two arrows.
    let only = narrow.then(|| set.position(view).unwrap_or(0));
    for (i, id) in SET_KEYS.into_iter().enumerate() {
        ui.show(id, i < views.len() && only.is_none_or(|at| at == i));
        let Some(v) = views.get(i) else { continue };
        let name = if views.len() > 5 && !narrow { v.short() } else { v.label() };
        ui.text(id, format_args!("{} {name}", i + 1)).active(id, *v == view);
    }
    ui.text(id!(views_channel), format_args!("CH{}", ch.number()))
        .text(id!(views_edit), format_args!("Edit CH{} set", ch.number()))
        .enable(id!(views_prev), set.neighbor(view, false) != view)
        .enable(id!(views_next), set.neighbor(view, true) != view);
}

struct PaneChips { on: [bool; 4], merged: [bool; 4], overlays: [bool; PANE_OVERLAY_KEYS.len()], time_axis: bool }

impl PaneChips {
    fn of(s: &Instrument, ch: Channel) -> Self {
        let on = s.control_channel_mask().unwrap_or([false; 4]);
        let group = s.view_groups[ch.index()];
        Self { on, merged: std::array::from_fn(|i| on[i] && s.view_groups[i] == group),
            overlays: PANE_OVERLAY_KEYS.map(|(_, kind)| s.pane_overlay(ch, kind)), time_axis: s.pane_preset(ch).is_wave() }
    }
}

/// What the selected pane holds. Its own channel is named first and says so.
fn show_pane_chips(ui: &mut Ui, ch: Channel, chips: &PaneChips) {
    for (i, id) in PANE_KEYS.into_iter().enumerate() {
        let own = i == ch.index();
        let on = chips.merged[i] && (chips.on[ch.index()] || own);
        ui.text(id, format_args!("{}CH{}{}", if on { "" } else { "+ " }, i + 1, if own && on { " main" } else { "" })).active(id, on);
        set_instance(ui, id, id!(main), own && on);
    }
    for ((id, _), (name, on)) in PANE_OVERLAY_KEYS.into_iter().zip(["Math", "FFT", "LA"].into_iter().zip(chips.overlays)) {
        ui.text(id, format_args!("{}{name}", if on { "" } else { "+ " })).active(id, on && chips.time_axis).enable(id, chips.time_axis);
    }
}

fn show_gallery(ui: &mut Ui, set: &SwipeSet, view: Preset) {
    for (tile, badge, v) in GALLERY {
        let at = set.position(v);
        ui.text(badge, fmt::from_fn(|f| match at { Some(i) => write!(f, "{}", i + 1), None => f.write_str("+") }));
        set_instance(ui, badge, id!(member), at.is_some());
        set_instance(ui, tile, id!(selected), v == view);
    }
    let (at, count) = (set.position(view), set.views().len());
    ui.enable(id!(view_earlier), at.is_some_and(|i| i > 0))
        .enable(id!(view_later), at.is_some_and(|i| i + 1 < count))
        .text(id!(swipe_note), format_args!("Swipe set · {count} view{}", if count == 1 { "" } else { "s" }));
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

/// On macOS the panel's own corner drags the window, beside the lights macOS draws. Under a
/// window manager the window has the stock caption instead (`caption_under_wm`).
pub(super) fn draws_mac_caption(cx: &Cx) -> bool {
    matches!(cx.os_type(), OsType::Macos) && !under_wm(cx)
}

/// Shows a text in a label that the panel shows. The text of a hidden one is never formatted.
fn sync_label<T: Display>(cx: &mut Cx, panel: &WidgetRef, path: &[LiveId], text: impl FnOnce(&mut Cx) -> T) {
    write_label(cx, panel, path, |cx, line| { readout::rewrite(line, text(cx)); });
}

fn write_label(cx: &mut Cx, panel: &WidgetRef, path: &[LiveId], write: impl FnOnce(&mut Cx, &mut String)) {
    thread_local! {
        static LINE: std::cell::Cell<String> = const { std::cell::Cell::new(String::new()) };
    }
    let label = panel.label(cx, path);
    if !visible_in_panel(cx, panel, &label) { return; }
    let mut line = LINE.take();
    line.clear();
    write(cx, &mut line);
    label.set_text(cx, &line);
    LINE.set(line);
}

#[test]
fn sync_labels_skip_hidden_and_unchanged_readouts() {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    let panel = cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        let root = script_eval!(vm, {
            use mod.widgets.*
            View{page := View{visible: false digits := Label{text: "—"}}}
        });
        WidgetRef::script_from_value(vm, root)
    });
    let digits = ids!(digits);
    sync_label(&mut cx, &panel, digits, |_| -> String { panic!("formatted hidden label") });
    assert_eq!(panel.label(&cx, digits).text(), "—");
    panel.widget(&cx, ids!(page)).set_visible(&mut cx, true);
    let show = |cx: &mut Cx, volts: f64| crate::test_alloc::measured(|| sync_label(cx, &panel, digits, |_| Quantity::amount(volts, 3, MathUnit::Volts)));
    show(&mut cx, 1.25);
    assert_eq!([5., 5., 2.5].map(|volts| show(&mut cx, volts)), [0; 3], "the readouts reuse one buffer");
    assert_eq!(panel.label(&cx, digits).text(), "2.50 V");
    panels::test_frame(&mut cx)(&mut cx, &panel);
    for (volts, redraws) in [(2.5, false), (5., true), (5., false)] {
        cx.new_draw_event = Default::default();
        show(&mut cx, volts);
        assert_eq!(cx.new_draw_event.will_redraw(), redraws, "{volts} V");
    }
}

#[test]
fn an_unseen_app_ticks_after_an_event_and_then_sleeps() {
    let (mut cx, mut app) = panels::panel_app();
    app.arm_unseen_tick(&mut cx);
    let armed = app.unseen_timer.0;
    assert_ne!(armed, 0);
    app.arm_unseen_tick(&mut cx);
    assert_eq!(app.unseen_timer.0, armed, "events share one tick");
    // A frame ticked just now: the timer has nothing to do.
    app.frame_ticked = Some(Instant::now());
    inst(&mut cx).dirty = false;
    app.unseen_tick(&mut cx);
    assert!(app.unseen_timer.is_empty(), "nothing moves");
    inst(&mut cx).dirty = true;
    app.unseen_tick(&mut cx);
    assert!(!app.unseen_timer.is_empty(), "an edit waits for its tick");
    let state = inst(&mut cx);
    state.dirty = false;
    assert!(state.at_rest());
    state.replay.open = true;
    assert!(!state.at_rest());
}

#[test]
fn settings_reuses_the_first_control_texture_across_plot_and_preview_redraws() {
    let (mut cx, mut app) = panels::panel_app();
    cx.get_global::<Instrument>().set_focus(false);
    app.load_visible_panels(&mut cx);
    let controls = app.panel.view(&cx, ids!(settings_contents));
    assert!(controls.cached_texture_id().is_none());
    app.tick_settings_modal(&mut cx, true);
    let mut frame = panels::test_frame(&mut cx);
    frame(&mut cx, &app.panel);
    let (cache, recorded) = controls.borrow().unwrap().texture_cache_ids().unwrap();
    let first = cx.draw_lists[recorded].redraw_id;
    let rect = Rect { pos: dvec2(0., 0.), size: dvec2(1024., 600.) };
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
    sync_label(&mut cx, &app.panel, ids!(link_state), |_| "Connected");
    assert_eq!(app.panel.label(&cx, ids!(link_state)).text(), "Connected");
    frame(&mut cx, &app.panel);
    assert_ne!(cx.draw_lists[recorded].redraw_id, first);
    assert!(cx.passes[cache].paint_dirty);
}
