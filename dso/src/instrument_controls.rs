use super::*;

impl Instrument {
    pub(super) fn request_screenshot(&mut self) {
        self.save_picture = true;
        self.dirty = true;
    }

    pub(super) fn request_default_setup(&mut self) {
        self.set_focus(false);
        self.confirm_default = true;
        self.dirty = true;
    }

    pub(super) fn set_fft_comparison(&mut self, channel: Channel, mode: spectrum::CompareMode) {
        self.dirty |= self.fft_comparison[channel.index()] != mode;
        self.fft_comparison[channel.index()] = mode;
    }

    pub(super) fn clear_fft_comparison(&mut self, channel: Channel) {
        if let Some(capture) = &self.capture { capture.spectrum_for(channel).clear_comparison(); }
        self.dirty = true;
    }

    pub(super) fn comparison_for(&self, scan: &spectrum::Spectrum) -> Option<Arc<spectrum::Comparison>> {
        let mode = self.fft_comparison[scan.channel.index()];
        if mode == spectrum::CompareMode::Live { return None; }
        self.capture.as_ref()?.spectrum_for(scan.channel).comparison_for(scan, mode)
    }

    pub(super) fn set_fft_markers(&mut self, channel: Channel, show: bool) {
        let slot = &mut self.fft_markers[channel.index()];
        self.dirty |= *slot != show;
        *slot = show;
    }

    pub(super) fn spectrum_view(&self, channel: Channel) -> plot::SpectrumView {
        self.spectrum_views[channel.index()]
    }

    pub(super) fn set_spectrum_view(&mut self, channel: Channel, view: plot::SpectrumView) {
        let slot = &mut self.spectrum_views[channel.index()];
        self.dirty |= *slot != view;
        *slot = view;
    }

    pub(super) fn set_trace_weight(&mut self, weight: f64) -> bool {
        if !weight.is_finite() || !(1.0..=6.0).contains(&weight) { return false; }
        self.trace_weight = weight;
        self.dirty = true;
        true
    }

    pub(super) fn toggle_wave_zoom(&mut self) -> bool {
        self.wave_zoom = !self.wave_zoom;
        self.dirty = true;
        true
    }

    pub(super) fn clear_display(&mut self) -> Result<(), String> {
        if self.capture.as_ref().is_some_and(Capture::can_control) {
            self.set(Control::ClearDisplay)?;
        }
        self.clear_record_history();
        self.meter_history = Default::default();
        if let Some(c) = &self.capture {
            for ch in CHANNELS { c.spectrum_for(ch).clear(); }
        }
        self.needs_display_clear = true;
        self.dirty = true;
        Ok(())
    }

    pub(super) fn open_logic_settings(&mut self) {
        self.set_trigger_menu(false);
        self.set_focus(false);
        self.logic_tab_requested = true;
        self.dirty = true;
    }

    pub(super) fn logic_enabled(&self) -> Option<bool> {
        self.capture.as_ref()?.logic().enabled
    }

    pub(super) fn spectrum_history_for(&self, frame: &Frame) -> Vec<Arc<spectrum::Spectrum>> {
        self.capture.as_ref().map_or_else(Vec::new, |c| c.spectrum_for(frame.channel).history_for(frame))
    }

    pub(super) fn set_trace_color(&mut self, color: Vec4f) {
        self.trace_colors[usize::from(self.selected_channel().number() - 1)] = Some(color);
        self.dirty = true;
    }

    pub(super) fn set_focus(&mut self, focus: bool) {
        #[cfg(all(target_os="linux", target_arch="aarch64", not(makepad_os)))]
        if !focus { shared_frames::revoke(); }
        self.pending_plot_tap = None;
        if self.focus != focus {
            self.focus = focus;
            if focus { self.network.visibility(false);self.audio.visibility(false);self.replay.close();self.fixture.stop();self.fixture.open=false;self.fra.open=false; self.generator_open = false; self.trigger_menu = false; self.confirm_default = false; }
            self.dirty = true;
        }
    }

    pub(super) fn toggle_touch_lock(&mut self) {
        self.touch_locked = !self.touch_locked;
        self.pending_plot_tap = None;
        self.dirty = true;
    }

    pub(super) fn open_channel_settings(&mut self) {
        self.requested_channel_tab = Some(self.selected_channel());
        self.set_focus(false);
        self.set_trigger_menu(false);
        self.dirty = true;
    }

    pub(super) fn set_overlays_visible(&mut self, visible: bool) -> std::io::Result<()> {
        self.dirty |= self.overlays_visible != visible;
        self.overlays_visible = visible;
        display_appearance::save_numbers(visible)
    }

    /// Seconds between the taps by the window's own clock, however late a slow frame reads them.
    const DOUBLE_TAP_TIME: f64 = 0.4;
    /// Fingers land this far apart on the 7" panel, also across the line between two panes.
    const DOUBLE_TAP_REACH: f64 = 40.;

    /// A tap on the scope screen, on whichever pane. The second one opens Settings.
    pub(super) fn plot_tap(&mut self, time: f64, pos: Vec2d) {
        if let Some((first, origin)) = self.pending_plot_tap.take() {
            if time - first <= Self::DOUBLE_TAP_TIME && origin.distance(&pos) <= Self::DOUBLE_TAP_REACH {
                self.set_trigger_menu(false);
                self.set_focus(false);
                return;
            }
        }
        self.pending_plot_tap = Some((time, pos));
    }

    pub(super) fn set_generator_menu(&mut self, open: bool) {
        if open { self.set_focus(false); self.set_trigger_menu(false); }
        self.generator_open = open;
        self.dirty = true;
    }

    pub(super) fn set_trigger_menu(&mut self, open: bool) {
        self.dirty |= self.generator_open || self.fra.open || self.fixture.open || self.replay.open || self.network.open;
        self.network.visibility(false);
        self.replay.close();
        if self.fixture.open {self.fixture.stop();self.fixture.open=false;}
        self.fra.open=false;
        self.generator_open = false;
        if open { self.set_focus(false); } else { self.trigger_path_open=false; }
        if self.trigger_menu != open {
            self.trigger_menu = open;
            self.dirty = true;
        }
    }

    pub(super) fn set_channel_layout(&mut self, layout: ChannelLayout) {
        let before = (self.channel_layout, self.view_groups);
        // An overlay is one pane for all. Leaving it gives each channel its own again, while
        // channels merged by hand stay together in the other layouts.
        if layout == ChannelLayout::Overlay { self.view_groups = [0; 4]; }
        else {
            if self.shown_layout() == ChannelLayout::Overlay { self.view_groups = [0, 1, 2, 3]; }
            self.last_multiview = layout;
        }
        self.channel_layout = layout;
        self.dirty |= before != (self.channel_layout, self.view_groups);
    }

    pub(super) fn channel_frames(&self) -> record_history::Frames {
        let Some(s) = &self.snapshot else { return Default::default(); };
        Self::fresh_frames(s, s.acquired_frames())
    }

    /// The newest frames as they came from the instrument.
    pub(super) fn acquired_frames(&self) -> record_history::Frames {
        self.acquired().map_or_else(Default::default, |s| Self::fresh_frames(s, s.acquired_frames()))
    }

    /// The record on display as it came from the instrument.
    pub(super) fn acquired_record(&self) -> record_history::Frames {
        if self.history_record().is_some() {
            self.record_history.current().map_or_else(Default::default, |(_, frames, _)| frames.clone())
        } else { self.acquired_frames() }
    }

    pub(super) fn plot_frames(&self) -> record_history::Frames {
        let Some(s) = &self.snapshot else { return Default::default(); };
        Self::fresh_frames(s, &s.frames)
    }

    fn fresh_frames(s: &Snapshot, frames: &record_history::Frames) -> record_history::Frames {
        std::array::from_fn(|i| {
            if s.channel_enabled.is_some_and(|mask| !mask[i]) { return None; }
            frames[i].as_ref().filter(|f| f.received_at.elapsed() < Duration::from_secs(3)).cloned()
        })
    }

    pub(super) fn display_frames(&self) -> record_history::Frames {
        if self.history_record().is_some() {
            self.record_history.current().map_or_else(Default::default, |(_, frames, _)| self.shown_record(frames))
        } else { self.channel_frames() }
    }

    pub(super) fn display_mask(&self) -> Option<[bool; 4]> {
        self.record_history.current().map(|(_, _, mask)| mask).or_else(|| self.snapshot.as_ref()?.channel_enabled)
    }

    pub(super) fn history_record(&self) -> Option<u64> { self.record_history.selected() }

    pub(super) fn toggle_record_history(&mut self) -> bool {
        let changed = self.record_history.toggle();
        self.dirty |= changed;
        changed
    }

    pub(super) fn step_record_history(&mut self, delta: i32) -> bool {
        let changed = self.record_history.step(delta);
        self.dirty |= changed;
        changed
    }

    pub(super) fn clear_record_history(&mut self) {
        self.record_history.clear();
        self.dirty = true;
    }

    pub(super) fn group_mask(&self, ch: Channel) -> u8 {
        let id = self.view_groups[ch.index()];
        CHANNELS.iter().filter(|c| self.view_groups[c.index()] == id)
            .fold(0, |mask, c| mask | 1 << c.index())
    }

    pub(super) fn pane_primary(&self, mask: u8) -> usize {
        let selected = self.selected_channel().index();
        if mask & (1 << selected) != 0 { return selected; }
        self.focus_order.iter().find(|c| mask & (1 << c.index()) != 0)
            .map_or(selected, |c| c.index())
    }

    pub(super) fn record_focus(&mut self, ch: Channel) {
        if let Some(pos) = self.focus_order.iter().position(|&previous| previous == ch) {
            self.focus_order[..=pos].rotate_right(1);
        }
    }

    pub(super) fn join_groups(&mut self, a: Channel, b: Channel) {
        let left = self.view_groups[a.index()];
        let right = self.view_groups[b.index()];
        if left != right {
            for id in &mut self.view_groups {
                if *id == left || *id == right { *id = left.min(right); }
            }
            self.dirty = true;
        }
    }

    pub(super) fn merge_channels(&mut self, a: Channel, b: Channel) -> bool {
        let enabled = self.snapshot.as_ref().and_then(|s| s.channel_enabled);
        if a == b || !enabled.is_some_and(|m| m[a.index()] && m[b.index()]) { return false; }
        self.join_groups(a, b);
        true
    }

    pub(super) fn unmerge_channel(&mut self, ch: Channel) -> bool {
        let remaining = self.group_mask(ch) & !(1 << ch.index());
        if remaining != 0 {
            let anchor = remaining.trailing_zeros() as u8;
            for c in CHANNELS {
                if remaining & (1 << c.index()) != 0 { self.view_groups[c.index()] = anchor; }
            }
            self.view_groups[ch.index()] = ch.index() as u8;
            if self.channel_layout == ChannelLayout::Overlay { self.channel_layout = self.last_multiview; }
            self.dirty = true;
        }
        true
    }

    pub(super) fn toggle_channel_pair(&mut self, a: Channel, b: Channel) -> Result<(), String> {
        if a == b { return Err("Choose two different channel keys".into()); }
        let enabled = self.control_channel_mask().ok_or("Waiting for channel visibility")?;
        let both_on = enabled[a.index()] && enabled[b.index()];
        if !both_on {
            self.set(Control::EnablePair(a, b))?;
        } else if !self.focus_pane_channel(a) {
            return Err("Unable to select the first channel".into());
        }
        if both_on && self.view_groups[a.index()] == self.view_groups[b.index()] {
            self.unmerge_channel(b);
        } else {
            self.join_groups(a, b);
        }
        Ok(())
    }

    pub(super) fn active_channel(&self) -> Option<Channel> {
        let snapshot = self.snapshot.as_ref()?;
        self.pane_channel.map(|(ch, _)| ch).or(self.peer_channel)
            .filter(|ch| snapshot.channel_enabled.is_some_and(|mask| mask[ch.index()]))
            .or(snapshot.active_channel)
    }

    pub(super) fn selected_channel(&self) -> Channel {
        self.pane_channel.map(|(ch, _)| ch).or(self.peer_channel).or_else(|| self.active_channel()).unwrap_or(Channel::Ch1)
    }

    pub(super) fn remember_channel(&mut self, channel: Option<Channel>) {
        let previous = self.selected_channel();
        self.peer_channel = None;
        self.pane_channel = channel.map(|ch| (ch, Instant::now()));
        if let Some(ch) = channel { self.record_focus(ch); }
        if self.selected_channel() != previous {
            self.mode_detents = 0;
            self.last_adjustment = None;
            self.dirty = true;
        }
    }

    /// A capture that acquires publishes from its own thread, and a viewer never does. That
    /// leaves an instrument that could not start: its subscribers hear that there is nothing.
    pub(super) fn publish_without_capture(&self) {
        if !self.viewer && self.capture.is_none() { crate::stream::publish(self.snapshot.as_deref()); }
    }

    pub(super) fn accept_snapshot(&mut self, next: Arc<Snapshot>) {
        let next = if self.acquired().is_some_and(|previous| Arc::ptr_eq(previous, &next)) {
            self.snapshot.clone().unwrap_or(next)
        } else {
            let acquired = next;
            let next = self.condition(acquired.clone());
            let session = self.capture.as_ref().and_then(Capture::session_started);
            let frames = acquired.acquired_frames();
            if self.raw.histogram.accumulating {
                let record = self.raw.source
                    .and_then(|ch| frames[ch.index()].as_deref())
                    .and_then(raw_record::Record::capture);
                if let Some(record) = record {
                    self.dirty |= self.raw.histogram.observe(&record, session);
                }
            }
            if let Some(rule) = &self.raw.test.rule {
                let f = frames[rule.base().channel.index()].as_deref();
                self.dirty |= self.raw.test.observe(f, session);
            }
            self.record_history.observe(&acquired, session);
            if let Some(f) = frames.iter().flatten().next() { self.usb_gadget.passthrough.observe(f); }
            let frames = next.acquired_frames();
            for ch in CHANNELS {
                let i = ch.index();
                let frame = frames[i].as_deref().filter(|_| next.channel_enabled.is_none_or(|on| on[i]));
                self.meter_history[i].observe(frame);
                self.statistics[i].observe(frame, next.setup.options[i], session);
            }
            next
        };
        let previous = self.selected_channel();
        if let Some((mask, sent)) = self.pending_channel_mask {
            if next.channel_enabled.is_none() || next.channel_enabled == Some(mask) || sent.elapsed() > Duration::from_secs(2) {
                self.pending_channel_mask = None;
            }
        }
        if self.peer_channel.is_some_and(|ch| next.channel_enabled.is_some_and(|on| !on[ch.index()])) {
            self.peer_channel = None;
        }
        if let Some((ch, requested)) = self.pane_channel {
            let was_on = self.snapshot.as_ref().and_then(|s| s.channel_enabled).is_some_and(|m| m[ch.index()]);
            // A physical key may enable and select in one operation. Allow its
            // readback to arrive without handing the next dial event to the old input.
            let expired = requested.elapsed() > Duration::from_secs(2);
            let enabling = self.pending_channel_mask.is_some_and(|(mask, _)| mask[ch.index()]);
            let disabled = next.channel_enabled.is_none_or(|mask| !mask[ch.index()] && !enabling && (was_on || expired));
            // A writable capture owns the confirmed selection once its queued
            // command lands. Read-only recordings keep their own pane focus.
            let confirmed = self.capture.as_ref().is_some_and(Capture::can_control)
                && next.active_channel == Some(ch) && next.channel_enabled.is_some_and(|mask| mask[ch.index()]);
            if disabled || confirmed { self.pane_channel = None; }
        }
        self.snapshot = Some(next);
        if previous != self.selected_channel() {
            self.record_focus(self.selected_channel());
            self.mode_detents = 0;
            self.last_adjustment = None;
            self.dirty = true;
        }
    }

    pub(super) fn focus_pane_channel(&mut self, ch: Channel) -> bool {
        if !self.snapshot.as_ref().and_then(|s| s.channel_enabled).is_some_and(|m| m[ch.index()]) {
            return false;
        }
        if self.capture.as_ref().is_some_and(Capture::can_control) {
            return self.set(Control::FocusChannel(ch)).is_ok();
        }
        self.remember_channel(Some(ch));
        true
    }

    pub(super) fn render_mode(&self) -> RenderMode { self.channel_modes[usize::from(self.selected_channel().number() - 1)] }
    pub(super) fn meter(&self) -> bool { self.channel_meters[usize::from(self.selected_channel().number() - 1)] }
    pub(super) fn set_meter(&mut self, meter: bool) { self.set_channel_meter(self.selected_channel(), meter); }

    pub(super) fn set_channel_meter(&mut self, channel: Channel, meter: bool) {
        let i = usize::from(channel.number() - 1);
        self.dirty |= self.channel_meters[i] != meter;
        self.channel_meters[i] = meter;
    }

    pub(super) fn channel_view_name(&self, channel: Channel) -> &'static str {
        let i = usize::from(channel.number() - 1);
        if self.channel_meters[i] { "meter" } else { self.channel_modes[i].name() }
    }

    pub(super) fn set_channel_render_mode(&mut self, channel: Channel, mode: RenderMode) {
        let i = usize::from(channel.number() - 1);
        if channel == self.selected_channel() { self.mode_detents = 0; }
        if mode == RenderMode::Multimeter && self.preset(channel) != Preset::Wave(mode) {
            self.before_multimeter[i] = self.preset(channel);
        }
        self.dirty |= self.channel_modes[i] != mode || self.channel_meters[i];
        self.channel_modes[i] = mode;
        self.channel_meters[i] = false;
    }

    pub(super) fn set_phase_inputs(&mut self, view: Channel, axes: [Channel; 2]) {
        let current = &mut self.phase_inputs[view.index()];
        if axes[0] != axes[1] && *current != axes {
            *current = axes;
            self.dirty = true;
        }
    }

    pub(super) fn set_render_mode(&mut self, mode: RenderMode) { self.set_channel_render_mode(self.selected_channel(), mode); }

    pub(super) fn preset(&self, ch: Channel) -> Preset {
        let i = usize::from(ch.number() - 1);
        if self.channel_meters[i] { Preset::Meter } else { Preset::Wave(self.channel_modes[i]) }
    }

    pub(super) fn set_preset(&mut self, ch: Channel, preset: Preset) {
        match preset {
            Preset::Wave(m) => self.set_channel_render_mode(ch, m),
            Preset::Meter => self.set_channel_meter(ch, true),
        }
    }

    pub(super) fn toggle_multimeter(&mut self) {
        if self.fixture.open { self.set_fixture_menu(false); return; }
        self.set_focus(true);
        let ch = self.selected_channel();
        let target = if self.preset(ch) == Preset::Wave(RenderMode::Multimeter) {
            self.before_multimeter[ch.index()]
        } else { Preset::Wave(RenderMode::Multimeter) };
        self.set_preset(ch, target);
    }

    pub(super) fn turn_mode_dial(&mut self, delta: i32) {
        let total = i64::from(self.mode_detents) + i64::from(delta);
        let steps = total / 2;
        if steps != 0 {
            let channel = self.selected_channel();
            self.set_preset(channel, self.preset(channel).step(steps));
        }
        self.mode_detents = (total % 2) as i32;
    }

    pub(super) fn set_waterfall_depth(&mut self, depth: f64) {
        let depth = depth.clamp(0.2, 1.0);
        if self.waterfall_depth != depth {
            self.waterfall_depth = depth;
            self.dirty |= self.channel_modes.into_iter().enumerate().any(|(i, mode)| {
                let enabled = self.snapshot.as_ref().and_then(|s| s.channel_enabled).map_or(i == 0, |m| m[i]);
                enabled && !self.channel_meters[i] && mode.is_3d()
            });
        }
    }

    pub(super) fn update_display_fps(&mut self) {
        let count = makepad_platform::frame_trace::presented_frames();
        let now = Instant::now();
        let (start, previous) = *self.presentation_sample.get_or_insert((now, count));
        let elapsed = now.duration_since(start);
        if elapsed >= Duration::from_secs(1) {
            self.display_fps = count.saturating_sub(previous) as f64 / elapsed.as_secs_f64();
            self.presentation_sample = Some((now, count));
        }
    }

    pub(super) fn frame(&self) -> Option<Arc<Frame>> {
        self.snapshot.as_ref()?.acquired_frames()[self.active_channel()?.index()].as_ref()
            .filter(|f| f.received_at.elapsed() < Duration::from_secs(3)).cloned()
    }

    pub(super) fn channel_setup(&self, ch: Channel) -> Option<(f64, f64, Coupling)> {
        self.snapshot.as_ref()?.setup.vertical[ch.index()]
    }

    pub(super) fn status(&self) -> &str {
        self.snapshot.as_ref().map(|s| s.status.as_str()).unwrap_or(&self.startup_error)
    }

    pub(super) fn spectrum_for(&self, frame: &Frame) -> Option<Arc<spectrum::Spectrum>> {
        if frame.synthetic_warmup { return None; }
        self.capture.as_ref()?.spectrum_for(frame.channel).latest_for(frame)
    }

    pub(super) fn trigger(&self) -> Option<TriggerSettings> {
        self.snapshot.as_ref()?.trigger
    }

    // Apply the next detent to the last fast turn while the hardware readback
    // is in flight. The axes and labels always show confirmed values.
    pub(super) fn adjust(&mut self, field: Adjustment, delta: i32) -> Result<(), String> {
        if matches!(field, Adjustment::VerticalScale | Adjustment::Offset) {
            let ch = self.selected_channel();
            if !self.control_channel_mask().is_some_and(|mask| mask[ch.index()]) {
                return Err("Enable an analog channel to use its vertical controls".into());
            }
            return self.adjust_channel(ch, field, delta);
        }
        let frame = self.frame();
        let horizontal = self.snapshot.as_ref().and_then(|s| s.setup.horizontal);
        type Setter = fn(f64) -> Control;
        let (source, actual, step, center, command): (_, _, _, _, Setter) = match (field, frame.as_deref()) {
            (Adjustment::Trigger, frame) => {
                let settings = self.trigger();
                let source = settings.map(|t| t.source);
                let level = settings.map(|t| t.level_volts).or_else(|| frame.map(|f| f.trigger_level))
                    .ok_or_else(|| "Waiting for trigger level readback".to_owned())?;
                if matches!(source, Some(TriggerSource::Digital(_))) {
                    return Err("Select an analog trigger source to adjust the voltage level".into());
                }
                let channels = self.channel_frames();
                let displayed = match source {
                    Some(TriggerSource::Channel(ch)) => channels[usize::from(ch.number() - 1)].as_deref(),
                    _ => None,
                };
                if delta == 0 && displayed.is_none() {
                    return Err("Display the trigger source waveform to set its midpoint".into());
                }
                let center = displayed.map_or(level, |f| (f.min_volts + f.max_volts) * 0.5);
                let step = displayed.map_or(0.1, |f| f.volts_per_div * 0.1);
                (source, level, step, center, Control::TriggerLevel)
            }
            (Adjustment::TimeScale | Adjustment::Delay, _) => {
                let (scale, delay) = horizontal.ok_or("Waiting for horizontal settings")?;
                if field == Adjustment::TimeScale { (None, scale, 0., 0., Control::SecondsPerDiv) }
                else { (None, delay, scale * 0.2, 0., Control::DelaySeconds) }
            }
            _ => unreachable!(),
        };
        self.step_adjustment(field, delta, source, actual, step, center, command)
    }

    pub(super) fn adjust_channel(&mut self, ch: Channel, field: Adjustment, delta: i32) -> Result<(), String> {
        let (scale, offset, _) = self.channel_setup(ch).ok_or("Waiting for channel settings")?;
        let (base, step) = match field {
            Adjustment::VerticalScale => (scale, 0.0),
            Adjustment::Offset => (offset, scale * 0.5),
            _ => return Err("Expected a vertical channel setting".into()),
        };
        self.step_adjustment(field, delta, Some(TriggerSource::Channel(ch)), base, step, 0.0, |v|
            if field == Adjustment::VerticalScale { Control::ChannelVoltsPerDiv(ch, v) } else { Control::ChannelOffset(ch, v) })
    }

    pub(super) fn step_adjustment(&mut self, field: Adjustment, delta: i32, source: Option<TriggerSource>, actual: f64,
        step: f64, center: f64, command: impl FnOnce(f64) -> Control) -> Result<(), String> {
        let base = self.last_adjustment
            .filter(|(t, k, src, _)| *k == field && *src == source && t.elapsed() < Duration::from_millis(450))
            .map_or(actual, |(_, _, _, v)| v);
        let next = match field {
            Adjustment::VerticalScale | Adjustment::TimeScale => shift_scale(base, delta),
            _ if delta == 0 => center,
            _ => base + step * delta as f64,
        };
        self.set(command(next))?;
        self.last_adjustment = Some((Instant::now(), field, source, next));
        Ok(())
    }

    pub(super) fn set(&mut self, control: Control) -> Result<(), String> {
        if matches!(control,Control::EdgeCriteria(..)) {self.require_edge_family()?;}
        self.capture.as_ref().ok_or_else(|| "Acquisition unavailable".to_string())?.set(control)?;
        self.note_channel_control(control);
        Ok(())
    }

    pub(super) fn control_channel_mask(&self) -> Option<[bool; 4]> {
        self.pending_channel_mask.map(|(mask, _)| mask)
            .or_else(|| self.snapshot.as_ref().and_then(|s| s.channel_enabled))
    }

    pub(super) fn channel_key_control(&self, ch: Channel) -> Result<Control, String> {
        let mask = self.control_channel_mask().ok_or("Waiting for channel visibility")?;
        Ok(if !mask[ch.index()] { Control::SelectChannel(ch) }
            else if self.selected_channel() == ch { Control::ChannelEnabled(ch, false) }
            else { Control::FocusChannel(ch) })
    }

    pub(super) fn note_channel_control(&mut self, control: Control) {
        if let Control::FocusChannel(ch) = control {
            self.remember_channel(Some(ch));
            return;
        }
        let enabled = self.control_channel_mask();
        let (ch, on, select) = match control {
            Control::SelectChannel(ch) => (ch, true, true),
            Control::ChannelEnabled(ch, on) => (ch, on, false),
            Control::ToggleChannel(ch) => {
                let Some(mask) = enabled else { return };
                (ch, !mask[ch.index()], true)
            }
            Control::EnablePair(first, second) => {
                if let Some(mut mask) = enabled {
                    mask[first.index()] = true;
                    mask[second.index()] = true;
                    self.pending_channel_mask = Some((mask, Instant::now()));
                }
                self.remember_channel(Some(first));
                return;
            }
            _ => return,
        };
        if let Some(mut mask) = enabled {
            mask[ch.index()] = on;
            self.pending_channel_mask = Some((mask, Instant::now()));
            if !on && self.selected_channel() == ch {
                self.remember_channel(CHANNELS.into_iter().find(|other| mask[other.index()]));
            }
        }
        if on && (select || enabled.is_some_and(|mask| !mask.contains(&true))) {
            self.remember_channel(Some(ch));
        }
    }
}
