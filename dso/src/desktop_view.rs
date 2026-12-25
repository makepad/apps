//! What the bench shows: its texts, lit keys and tables, read from the instrument.
use super::*;
use crate::{
    bus_display, bus_measure, conditioning::hertz, desktop_actions::*, desktop_mode::*, desktop_theme::{Ink, LOGIC, MATH, USB},
    desktop_widgets::{cell, Column, DsoDeskTable, Scene, TimePane}, display_appearance::Theme,
    gated_measurement::Metric, measurement_gizmos::GizmoKind,
};

/// The panes beside the scope: as many as there are channels, and one for the math trace.
pub(crate) const PANES: [LiveId; 5] = [id!(dk_pane0), id!(dk_pane1), id!(dk_pane2), id!(dk_pane3), id!(dk_pane4)];
/// The cards and their switches, in the order of `CardKind::ALL`.
pub(crate) const CARDS: [LiveId; 5] = [id!(dk_lens), id!(dk_measure), id!(dk_display), id!(dk_packet_card), id!(dk_ascii)];
pub(crate) const CARD_KEYS: [LiveId; 5] = [id!(dk_t_lens), id!(dk_t_measure), id!(dk_t_display), id!(dk_t_packets), id!(dk_t_ascii)];
/// In the order of `GizmoKind::ALL`. The two timing readings share a single span.
pub(crate) const GIZMO_KEYS: [LiveId; 7] = [id!(dk_gate), id!(dk_vpp), id!(dk_vavg), id!(dk_freq_period), id!(dk_duty), id!(dk_ref), id!(dk_delay)];
const READINGS: [LiveId; 5] = [id!(dk_row0), id!(dk_row1), id!(dk_row2), id!(dk_row3), id!(dk_row4)];
const CHIPS: [LiveId; 7] = [id!(dk_ch1), id!(dk_ch2), id!(dk_ch3), id!(dk_ch4), id!(dk_la), id!(dk_math), id!(dk_usb)];
/// The names of the workspaces, and those for a window with less room.
const SPACES: [(&str, &str); 5] = [("Focus", "Focus"), ("Split", "Split"), ("Mixed-Signal", "Mixed"), ("Spectrum + 3D", "Spectrum"), ("Quad", "Quad")];
/// The narrowest window for the long names.
const ROOMY: f64 = 1320.;
/// A narrower one leaves the themes to the Settings sheet.
const THEME_KEY: f64 = 1110.;

const LOG_COLUMNS: [Column; 4] = [("Time", 92.), ("Frame", 100.), ("Payload", 0.), ("Status", 62.)];
/// The measurement card's head, and each of its rows.
const MEASURE_HEAD: f64 = 52.;
const MEASURE_ROW: f64 = 22.;

/// Sets a value of a key's, a dot's or a strip's own picture.
fn tint(ui: &mut Ui, path: &[LiveId], field: LiveId, value: &[f32]) {
    let widget = ui.at(path);
    if let Some(mut view) = widget.borrow_mut::<View>() {
        if view.draw_bg.draw_vars.set_dyn_instance_changed(ui.cx, field, value) { view.redraw(ui.cx); }
    } else if let Some(mut button) = widget.borrow_mut::<Button>() {
        if button.draw_bg.draw_vars.set_dyn_instance_changed(ui.cx, field, value) { button.redraw(ui.cx); }
    };
}

fn ink(ui: &mut Ui, path: &[LiveId], field: LiveId, ink: Ink, theme: Theme) {
    let color = ink.color(theme);
    tint(ui, path, field, &[color.x, color.y, color.z, color.w]);
}

fn dot(ui: &mut Ui, path: &[LiveId], color: Ink, theme: Theme) { ink(ui, path, id!(ink), color, theme); }

fn color_text(ui: &mut Ui, path: &[LiveId], ink: Ink, theme: Theme) {
    ui.at(path).as_label().set_text_color(ui.cx, ink.color(theme));
}

fn title_case(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn state_word(status: Option<TriggerStatus>) -> (&'static str, Ink) {
    match status {
        Some(TriggerStatus::Triggered) => ("TRIG'D", Ink::Good),
        Some(TriggerStatus::Auto) => ("AUTO", Ink::Accent),
        Some(TriggerStatus::Waiting) => ("WAIT", Ink::Warn),
        Some(TriggerStatus::Stopped) => ("STOP", Ink::Bad),
        None => ("NO DATA", Ink::Dim),
    }
}

fn trigger_text(t: &TriggerSettings) -> String {
    let edge = match t.slope { TriggerSlope::Rising => "↑", TriggerSlope::Falling => "↓", TriggerSlope::Either => "↕" };
    let source = match t.source {
        TriggerSource::Channel(ch) => format!("CH{}", ch.number()),
        TriggerSource::Digital(n) => format!("D{n}"),
        TriggerSource::Reference(n) => format!("Ref {n}"),
    };
    format!("{source} {edge} {}", volts(t.level_volts, 3))
}

/// What a view is called above its pane.
fn view_name(mode: RenderMode) -> &'static str {
    match mode {
        RenderMode::Trace => "Trace",
        RenderMode::Phosphor => "Phosphor",
        RenderMode::Spectrum => "Spectrum",
        RenderMode::SpectrumScroll => "Spectrogram",
        RenderMode::Waterfall => "Waterfall",
        RenderMode::Surface => "Surface",
        RenderMode::Phase => "XY",
        _ => "View",
    }
}

/// Gives a new bench the colours that stay as long as it does.
pub(crate) fn prepare(cx: &mut Cx, bench: &Bench) {
    inst(cx).hover_gizmo(None);
    let theme = inst(cx).theme;
    let caption = app_display::draws_mac_caption(cx);
    let ui = &mut bench.shell.ui(cx);
    ui.show(id!(dk_window_keys), caption);
    let leads = [0, 1, 2, 3, LOGIC, MATH, USB];
    for (chip, lead) in CHIPS.into_iter().zip(leads) { ink(ui, &[chip], id!(accent), Ink::Lead(lead), theme); }
    let ui = &mut bench.over.ui(cx);
    for (key, kind) in GIZMO_KEYS.into_iter().zip(GizmoKind::ALL) { ui.text(&[key, id!(dk_label)], kind.label()); }
    for (row, lead) in READINGS.into_iter().zip([0, 1, 2, 3, MATH]) { dot(ui, &[row, id!(dk_dot)], Ink::Lead(lead), theme); }
    dot(ui, &[id!(dk_lane), id!(dk_dot)], Ink::Lead(LOGIC), theme);
    ui.text(&[id!(dk_row4), id!(dk_name)], "Math");
    for (i, row) in READINGS.into_iter().enumerate().take(4) { ui.text(&[row, id!(dk_name)], format_args!("CH{}", i + 1)); }
}

impl App {
    pub(super) fn show_bench(&mut self, cx: &mut Cx) {
        let width = self.ui.window(cx, ids!(main_window)).get_inner_size(cx).x;
        self.show_bar(cx, width == 0. || width >= ROOMY);
        self.bench.shell.ui(cx).show(id!(dk_theme), width == 0. || width >= THEME_KEY);
        self.show_foot(cx);
        self.show_heads(cx);
        self.show_measurements(cx);
        self.show_display(cx);
        self.show_packets(cx);
    }

    fn show_bar(&mut self, cx: &mut Cx, roomy: bool) {
        let shell = self.bench.shell.clone();
        if self.bench.roomy != Some(roomy) {
            self.bench.roomy = Some(roomy);
            for (id, wide, narrow) in [(id!(dk_chips), 400., 332.), (id!(dk_space), 384., 250.), (id!(dk_time), 124., 106.)] {
                shell.view(cx, &[id]).set_walk(cx, Walk::fixed(if roomy { wide } else { narrow }, 24.));
            }
            let ui = &mut shell.ui(cx);
            for (key, (long, short)) in PICKS.into_iter().zip(SPACES) { ui.text(&[id!(dk_space), key], if roomy { long } else { short }); }
        }
        let s = inst(cx);
        let (theme, selected, space, sheet) = (s.theme, s.selected_channel(), s.desk.space, !s.focus);
        let mask = s.snapshot.as_ref().and_then(|s| s.channel_enabled);
        let (logic, math, usb) = (s.logic_enabled(), s.math(MATH_VIEW).enabled, s.usb_gadget.open);
        let scale = s.snapshot.as_ref().and_then(|s| s.setup.horizontal).map(|h| seconds(h.0, 3));
        let running = s.trigger().map(|t| t.status != TriggerStatus::Stopped);
        let ui = &mut shell.ui(cx);
        for (ch, chip) in CHANNELS.into_iter().zip(CHIPS) {
            let on = mask.is_some_and(|m| m[ch.index()]);
            ui.active(chip, on).enable(chip, mask.is_some());
            tint(ui, &[chip], id!(chosen), &[f32::from(u8::from(on && ch == selected))]);
        }
        ui.active(id!(dk_la), logic == Some(true)).enable(id!(dk_la), logic.is_some()).active(id!(dk_math), math).active(id!(dk_usb), usb);
        for (i, key) in PICKS.into_iter().enumerate().take(SPACES.len()) { ui.active(&[id!(dk_space), key], space as usize == i); }
        let steps = scale.is_some();
        ui.text(&[id!(dk_time), id!(dk_value)], OrDash(scale)).enable(&[id!(dk_time), id!(dk_less)], steps).enable(&[id!(dk_time), id!(dk_more)], steps)
            .text(id!(dk_run), if running == Some(false) { "Run" } else { "Stop" }).active(id!(dk_run), running == Some(true)).enable(id!(dk_run), running.is_some())
            .text(id!(dk_theme), title_case(theme.name())).active(id!(dk_settings), sheet);
    }

    fn show_foot(&self, cx: &mut Cx) {
        let recent = self.last_error.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(6)).map(|(_, e)| e.clone());
        let s = inst(cx);
        let theme = s.theme;
        let trigger = s.trigger();
        let (word, color) = state_word(trigger.map(|t| t.status));
        let (foot, times, volts, gizmos) = (s.desk.foot, s.desk.times.on, s.desk.volts.on, s.gizmos.enabled);
        let cards = CardKind::ALL.map(|kind| s.desk.card(kind).open);
        // Without a signal the line says what the instrument waits for.
        let status = if s.frame().is_none() { s.status().split_whitespace().take(10).collect::<Vec<_>>().join(" ") } else { String::new() };
        let note = recent.as_ref().map_or(Ink::Dim, |text| if text.starts_with("Saved ") { Ink::Good } else { Ink::Bad });
        let ui = &mut self.bench.shell.ui(cx);
        ui.show(id!(dk_foot), foot);
        if !foot { return; }
        dot(ui, &[id!(dk_state_dot)], color, theme);
        color_text(ui, &[id!(dk_state)], color, theme);
        color_text(ui, &[id!(dk_note)], note, theme);
        ui.text(id!(dk_state), word).text(id!(dk_trigger), trigger.map_or_else(String::new, |t| trigger_text(&t))).text(id!(dk_note), recent.unwrap_or(status))
            .active(id!(dk_times), times).active(id!(dk_volts), volts).active(id!(dk_gizmos), gizmos);
        for (key, open) in CARD_KEYS.into_iter().zip(cards) { ui.active(key, open); }
    }

    fn show_heads(&self, cx: &mut Cx) {
        let s = inst(cx);
        let (theme, ch, on) = (s.theme, s.selected_channel(), s.channels_on());
        let group = s.group_mask(ch);
        let title = |on: [bool; 4]| CHANNELS.into_iter().filter(|c| on[c.index()] && group & 1 << c.index() != 0).map(|c| format!("CH{}", c.number())).collect::<Vec<_>>().join(" + ");
        let mut name = title(on);
        if name.is_empty() { name = "No channel on".into(); }
        // Each channel's own scale stands beside its name.
        let about = |ch: Channel| s.channel_setup(ch).map_or_else(String::new, |(scale, _, coupling)| format!("{}/div · {}", volts(scale, 3), coupling.token()));
        let mode = if let Preset::Wave(mode) = s.preset(ch) { VIEWS.iter().position(|v| *v == mode) } else { None };
        // The picture names its own scales while it shows its numbers.
        let numbers = s.overlays_visible;
        let mut text = if on[ch.index()] && !numbers { about(ch) } else { String::new() };
        if let Some(record) = s.history_record() { text = format!("Record {record}  {text}"); }
        let panes: Vec<_> = self.bench.plan.panes.iter().map(|(_, show)| match *show {
            Show::Channel(ch) => (Ink::Lead(ch.index()), format!("CH{}", ch.number()), if numbers { String::new() } else { about(ch) }, None),
            Show::View(mode, _) => (Ink::Lead(ch.index()), format!("CH{}", ch.number()), String::new(), Some(view_name(mode))),
            Show::Math => (Ink::Lead(MATH), "Math".into(), plot::math_text(&s.math(MATH_VIEW)), None),
        }).collect();
        let (config, bus) = (s.bus.config, s.desk.space == Space::Mixed);
        let traffic = if s.bus.readings.is_empty() { s.bus.message.clone() } else { bus_measure::summary(&s.bus.readings) };
        let over = &self.bench.over;
        let ui = &mut over.ui(cx);
        let head = id!(dk_scene_head);
        dot(ui, &[head, id!(dk_dot)], Ink::Lead(ch.index()), theme);
        ui.text(&[head, id!(dk_title)], name).text(&[head, id!(dk_text)], text);
        for (i, key) in PICKS.into_iter().enumerate().take(VIEWS.len()) { ui.active(&[id!(dk_view), key], mode == Some(i)); }
        for (id, (color, name, text, view)) in PANES.into_iter().zip(panes) {
            dot(ui, &[id, id!(dk_dot)], color, theme);
            ui.text(&[id, id!(dk_title)], name).text(&[id, id!(dk_text)], text).text_or_hide(&[id, id!(dk_next)], view.map(|v| format!("{v}  ›")));
        }
        dot(ui, &[id!(dk_lens), id!(dk_dot)], Ink::Lead(ch.index()), theme);
        ui.text(&[id!(dk_lens), id!(dk_text)], format_args!("CH{}", ch.number()));
        if bus {
            ui.text(&[id!(dk_lane), id!(dk_title)], config.protocol.name()).text(&[id!(dk_lane), id!(dk_text)], traffic);
            ui.at(id!(dk_packets)).redraw(ui.cx);
        }
    }

    fn show_measurements(&self, cx: &mut Cx) {
        let s = inst(cx);
        let (open, expanded) = (s.desk.card(CardKind::Measure).open, s.gizmos.enabled);
        if s.gizmos.hovered.is_some() && (!open || !expanded) { s.hover_gizmo(None); }
        if !open { return; }
        self.bench.over.ui(cx).show(id!(dk_readings), !expanded).show(id!(dk_gizmo_rows), expanded).show(id!(dk_gizmo_channel), expanded);
        if expanded {
            let s = inst(cx);
            let ch = s.selected_channel();
            // Header, five rows and their spacing, padding and bottom border.
            s.desk.card_mut(CardKind::Measure).size.y = 28. + 5. * 24. + 4. * 3. + 10.;
            let stats = &s.statistics[ch.index()];
            let [from, to] = stats.gate;
            let fresh = s.channel_frames()[ch.index()].is_some();
            let hint = if fresh { stats.row(Metric::PeakToPeak).current.err().unwrap_or("Click to pin") } else { "Waiting for waveform" };
            let [pp, avg, hz, period, duty] = [Metric::PeakToPeak, Metric::Mean, Metric::Frequency, Metric::Period, Metric::Duty]
                .map(|m| if fresh { stats.gizmo_reading(m) } else { "—".into() });
            let theme = s.theme;
            let pins = GizmoKind::ALL.map(|kind| (s.gizmos.pinned(kind), s.gizmos.hovered == Some(kind)));
            let ui = &mut self.bench.over.ui(cx);
            ui.text(id!(dk_gizmo_channel), format_args!("CH{}   ·   {hint}", ch.number()))
                .text(ids!(dk_gate.dk_label), format_args!("Gate  {from}–{to}%"))
                .text(ids!(dk_vpp.dk_value), pp).text(ids!(dk_vavg.dk_value), avg)
                .text(ids!(dk_freq_period.dk_value), format_args!("{hz}  ·  {period}")).text(ids!(dk_duty.dk_value), duty);
            for (key, (pinned, hovered)) in GIZMO_KEYS.into_iter().zip(pins) {
                let face = if pinned { Ink::Chip } else { Ink::Tile };
                ink(ui, &[key], id!(color), face, theme);
                ink(ui, &[key], id!(border_color), if hovered { Ink::Accent } else { face }, theme);
                dot(ui, &[key, id!(dk_dot)], if pinned { Ink::Accent } else { Ink::Rim }, theme);
            }
            return;
        }
        let plots = self.panes_with_time(cx).into_iter().chain([self.panel.widget(cx, ids!(plot))]);
        let span = plots.filter_map(|plot| plot.borrow::<plot::DsoPlot>().and_then(|p| p.math_span(MATH_VIEW))).next();
        let s = inst(cx);
        let on = s.channels_on();
        let math = s.math(MATH_VIEW).enabled;
        let frames = s.channel_frames();
        let rows: [_; 4] = std::array::from_fn(|i| on[i].then(|| frames[i].as_deref().map_or_else(|| ["—".to_owned(), "—".to_owned(), "—".to_owned()], |f| [
            f.timing().map_or_else(|_| "—".into(), |t| hertz(t.frequency_hz)), amount(f.max_volts - f.min_volts, 3, f.unit), amount(f.rms_volts, 3, f.unit)])));
        let shown = on.iter().filter(|on| **on).count() + usize::from(math);
        let height = MEASURE_HEAD + MEASURE_ROW * shown.max(1) as f64;
        s.desk.card_mut(CardKind::Measure).size.y = height;
        let math = math.then(|| ["—".to_owned(), span.map_or_else(|| "—".into(), |(v, unit)| amount(v, 3, unit)), "—".to_owned()]);
        let ui = &mut self.bench.over.ui(cx);
        for (row, texts) in READINGS.into_iter().zip(rows.into_iter().chain([math])) {
            ui.show(row, texts.is_some());
            if let Some([hz, pp, rms]) = texts { ui.text(&[row, id!(dk_hz)], hz).text(&[row, id!(dk_pp)], pp).text(&[row, id!(dk_rms)], rms); }
        }
        ui.show(id!(dk_empty), shown == 0);
    }

    fn show_display(&self, cx: &mut Cx) {
        const ROOM: (f64, f64) = (256., 128.);
        let s = inst(cx);
        if !s.desk.card(CardKind::Display).open { return; }
        let (screen, config, message) = (s.bus.screen.clone(), s.bus.config, s.bus.message.clone());
        let drives = !bus_display::choices(config.protocol).is_empty();
        let note = match &screen {
            Some(screen) => screen.text(),
            None if !drives => format!("{} drives no display", config.protocol.name()),
            None if !message.is_empty() => message,
            None if s.bus.table.is_none() => "Waiting for bus traffic".into(),
            None => "Detect names it from its traffic".into(),
        };
        let ui = &mut self.bench.over.ui(cx);
        ui.text(&[id!(dk_display), id!(dk_text)], screen.as_ref().map_or_else(String::new, |s| bus_display::spec_text(&s.spec)))
            .text(&[id!(dk_display), id!(dk_note)], note)
            .enable(id!(dk_detect), drives).enable(&[id!(dk_display), id!(dk_next)], drives);
        let image = ui.at(id!(dk_screen));
        if let Some(mut image) = image.borrow_mut::<Image>() {
            // The picture keeps the display's proportions inside its frame.
            if let Some((w, h)) = screen.as_ref().map(|s| (s.size.0 as f64, s.size.1 as f64)).filter(|(w, h)| *w > 0. && *h > 0.) {
                let scale = (ROOM.0 / w).min(ROOM.1 / h);
                let walk = Walk::fixed(w * scale, h * scale);
                if image.walk(ui.cx).width != walk.width || image.walk(ui.cx).height != walk.height { image.walk = walk; image.redraw(ui.cx); }
            }
        }
        bus_panel::show_screen(ui.cx, &image, screen.as_ref());
    }

    fn show_packets(&mut self, cx: &mut Cx) {
        let s = inst(cx);
        if !s.desk.card(CardKind::Packets).open { return; }
        let errors = s.desk.errors;
        let name = s.bus.config.protocol.name();
        // A row's text is made only when the log has new lines.
        let stamp = Some((s.desk.log.revision, errors));
        let rows = (self.bench.logged != stamp).then(|| s.desk.log.lines(errors).map(|line| {
            let ink = if line.bad { Ink::Bad } else { Ink::Plain };
            vec![cell(seconds(line.time, 4), Ink::Muted), cell(line.frame, ink), cell(line.payload.as_str(), ink),
                cell(line.status, if line.bad { Ink::Bad } else { Ink::Good })]
        }).collect());
        self.bench.logged = stamp;
        let over = self.bench.over.clone();
        over.ui(cx).text(&[id!(dk_packet_card), id!(dk_text)], name).active(id!(dk_errors), errors);
        let table = over.widget(cx, ids!(dk_log));
        if let (Some(rows), Some(mut table)) = (rows, table.borrow_mut::<DsoDeskTable>()) { table.show(cx, &LOG_COLUMNS, rows, "Waiting for decoded frames"); };
    }

    /// What lies over the signals, where the panes last drew them.
    pub(crate) fn surface_scene(&self, cx: &mut Cx) -> Scene {
        let plan = &self.bench.plan;
        let head = |r: Rect| Rect { size: dvec2(r.size.x, HEAD), ..r };
        let mut plots = self.panes_with_time(cx);
        if plan.scene.is_some() { plots.insert(0, self.panel.widget(cx, ids!(plot))); }
        let logic = plan.packets.is_some().then(|| self.panel.widget(cx, ids!(logic_plot)).area().rect(cx)).filter(|r| r.size.y > 0.);
        let usb = inst(cx).usb_gadget.open.then(|| self.panel.widget(cx, ids!(usb_gadget_workspace)).area().rect(cx));
        let Some(s) = cx.get_global_ref::<Instrument>() else { return Scene::default() };
        let mut scene = Scene { theme: s.theme, bars: plan.bars.clone(), ..Scene::default() };
        scene.holes = plan.scene.iter().copied().chain(plan.panes.iter().map(|p| p.0)).map(head).chain(usb).collect();
        let window = s.time_window();
        let full = s.snapshot.as_ref().and_then(|s| s.setup.horizontal).map(|(scale, delay)| (delay, 10. * scale));
        let selected = s.selected_channel();
        for plot in &plots {
            let Some(plot) = plot.borrow::<plot::DsoPlot>() else { continue };
            scene.flags.extend(plot.flags(s));
            scene.moved.extend(plot.flat_panes(s).map(|(rect, ..)| rect));
            for (rect, group, _) in plot.wave_panes(s) {
                if let Some((middle, span)) = window { scene.panes.push(TimePane { rect, middle, span }); }
                if group & 1 << selected.index() == 0 || scene.volts.is_some() || !s.desk.volts.on { continue; }
                if let (Some(shares), Some((scale, offset, _))) = (s.desk.volts.at, s.channel_setup(selected)) {
                    let [a, b] = shares.map(|share| (0.5 - share) * 8. * scale - offset);
                    scene.volts = Some((rect, shares, [volts(a, 3), volts(b, 3), volts((a - b).abs(), 3)]));
                }
            }
        }
        // The panes that the scope divides itself.
        let main = plots.first().filter(|_| plan.scene.is_some()).and_then(|plot| plot.borrow::<plot::DsoPlot>().map(|p| p.lower_panes(cx, s)));
        if let Some((all, [math, spectrum])) = main {
            let end = all.pos.y + all.size.y;
            let bar = |pane: Rect, cut: Cut, end: f64| Bar::level(all.pos.x, pane.pos.y - 0.5 * GAP, all.size.x, cut, all.pos.y, end - all.pos.y);
            if let Some(pane) = math {
                scene.bars.push(bar(pane, Cut::Math, spectrum.map_or(end, |s| s.pos.y)));
                if let Some((middle, span)) = window { scene.panes.push(TimePane { rect: pane, middle, span }); }
            }
            if let Some(pane) = spectrum { scene.bars.push(bar(pane, Cut::At(0), end)); }
        }
        if let (Some(rect), Some(room)) = (logic, plan.scene) {
            scene.bars.push(Bar::level(rect.pos.x, rect.pos.y - 0.5 * GAP, rect.size.x, Cut::At(0), room.pos.y + HEAD, room.size.y - HEAD));
            if let Some((middle, span)) = full { scene.panes.push(TimePane { rect, middle, span }); }
        }
        if let (Some(lane), Some((middle, span))) = (plan.packets, full) {
            scene.panes.push(TimePane { rect: Rect { pos: lane.pos + dvec2(0., HEAD), size: lane.size - dvec2(0., HEAD) }, middle, span });
        }
        scene.times = s.desk.times.at.filter(|_| s.desk.times.on && !scene.panes.is_empty());
        scene
    }
}
