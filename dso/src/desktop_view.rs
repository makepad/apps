//! What the bench shows: its texts, lit keys and tables, read from the instrument.
use super::*;
use crate::{
    bus_decode::Protocol, bus_display, bus_measure, conditioning::{hertz, numbers, Filter as Prefilter}, desktop_actions::*, desktop_mode::{*, Tab},
    desktop_theme::{Ink, AFG, LOGIC, MATH, USB}, desktop_widgets::{cell, Column, DsoDeskTable}, display_appearance::{PanelPower, Theme},
    display_emu::detect::DisplayControllerSpec, gated_measurement::Metric, trigger_family::Family,
};

/// The groups that fold. `Desk::folded` has a bit for each.
pub(crate) const SECTIONS: [LiveId; 27] = [
    id!(dk_sec_analog), id!(dk_sec_logic), id!(dk_sec_buses), id!(dk_sec_io), id!(dk_sec_refs),
    id!(dk_sec_vertical), id!(dk_sec_front), id!(dk_sec_prefilter), id!(dk_sec_math), id!(dk_sec_views),
    id!(dk_sec_source), id!(dk_sec_family), id!(dk_sec_level), id!(dk_sec_path), id!(dk_sec_position),
    id!(dk_sec_protocol), id!(dk_sec_lines), id!(dk_sec_display), id!(dk_sec_summary),
    id!(dk_sec_afg), id!(dk_sec_fra), id!(dk_sec_replay),
    id!(dk_sec_theme), id!(dk_sec_layout), id!(dk_sec_screens), id!(dk_sec_remote), id!(dk_sec_setup),
];
const PAGES: [LiveId; 5] = [id!(dk_page0), id!(dk_page1), id!(dk_page2), id!(dk_page3), id!(dk_page4)];
const BODIES: [(LiveId, LiveId); 4] = [(id!(dk_body0), id!(dk_tools0)), (id!(dk_body1), id!(dk_tools1)), (id!(dk_body2), id!(dk_tools2)), (id!(dk_body3), id!(dk_tools3))];
const KPIS: [LiveId; 6] = [id!(dk_kpi0), id!(dk_kpi1), id!(dk_kpi2), id!(dk_kpi3), id!(dk_kpi4), id!(dk_kpi5)];
const READS: [LiveId; 6] = [id!(dk_read0), id!(dk_read1), id!(dk_read2), id!(dk_read3), id!(dk_read4), id!(dk_read5)];
/// The parts that keep their pictures while the traces beside them are drawn anew.
const LISTS: [LiveId; 9] = [id!(dk_bar1), id!(dk_bar2), id!(dk_head), id!(dk_rail), id!(dk_inspector), id!(dk_dock), id!(dk_ribbon), id!(dk_cursor_bar), id!(dk_foot)];

/// The narrowest windows with room for the acquisition keys, the trigger's numbers and the
/// source in the toolbar.
const ACQUIRE_WIDTH: f64 = 1400.;
const PILL_WIDTH: f64 = 1160.;
const IDENTITY_WIDTH: f64 = 1290.;

/// The room between the side panels. `Close` names only the channels in the header and moves the
/// dock's keys together; `Tight` also leaves out the last reading and the dock's own close key,
/// which the outliner and the toolbar repeat.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) enum Room { Tight, Close, Wide }

impl Room {
    fn of(width: f64) -> Self {
        if width < 560. { Self::Tight } else if width < 800. { Self::Close } else { Self::Wide }
    }
}

/// The widths of the dock's tabs and the log's filters in each `Room`.
const DOCK_KEYS: [(LiveId, [f64; 3]); 2] = [(id!(dk_dock_tabs), [250., 296., 409.]), (id!(dk_filter), [172., 172., 230.])];

const DOCK_TABS: [(&str, &str); 4] = [("Protocol Log", "Log"), ("Measurements", "Statistics"), ("Display Emulator", "Display"), ("Splash Bench", "Bench")];
const LOG_COLUMNS: [Column; 6] = [("#", 64.), ("Time", 96.), ("Bus", 76.), ("Frame", 112.), ("Payload", 0.), ("Status", 90.)];
const STATS_COLUMNS: [Column; 9] = [("Ch", 44.), ("Metric", 0.), ("Now", 0.), ("Min", 0.), ("Mean", 0.), ("Max", 0.), ("σ", 0.), ("N", 56.), ("Unit", 48.)];
const CHECK_COLUMNS: [Column; 4] = [("Check", 0.), ("Measured", 0.), ("Limits", 0.), ("Result", 60.)];

pub(crate) fn section(id: LiveId) -> usize { SECTIONS.iter().position(|s| *s == id).expect("a section of the bench") }

/// Colours a key's lit face or a strip.
fn tint(ui: &mut Ui, path: &[LiveId], field: LiveId, color: Vec4f) {
    let widget = ui.at(path);
    let value = [color.x, color.y, color.z, color.w];
    if let Some(mut view) = widget.borrow_mut::<View>() {
        if view.draw_bg.draw_vars.set_dyn_instance_changed(ui.cx, field, &value) { view.redraw(ui.cx); }
    } else if let Some(mut button) = widget.borrow_mut::<Button>() {
        if button.draw_bg.draw_vars.set_dyn_instance_changed(ui.cx, field, &value) { button.redraw(ui.cx); }
    };
}

fn dot(ui: &mut Ui, id: LiveId, ink: Ink, theme: Theme) { tint(ui, &[id], id!(ink), ink.color(theme)); }

fn color_text(ui: &mut Ui, path: &[LiveId], ink: Ink, theme: Theme) {
    ui.at(path).as_label().set_text_color(ui.cx, ink.color(theme));
}

/// Lights one key of a choice.
fn pick(ui: &mut Ui, group: LiveId, count: usize, on: Option<usize>) {
    for (i, key) in PICKS.into_iter().enumerate().take(count) { ui.active(&[group, key], on == Some(i)); }
}

/// A choice that needs a readback, or a state, to be of use.
fn pick_if(ui: &mut Ui, group: LiveId, count: usize, on: Option<usize>, usable: bool) {
    pick(ui, group, count, on);
    for key in PICKS.into_iter().take(count) { ui.enable(&[group, key], usable); }
}

fn value(ui: &mut Ui, group: LiveId, text: impl Display) { ui.text(&[group, id!(dk_value)], text); }

/// A value between its steps, or a dash with the steps off while there is no readback.
fn stepper(ui: &mut Ui, group: LiveId, text: Option<impl Display>) {
    let usable = text.is_some();
    value(ui, group, OrDash(text));
    ui.enable(&[group, id!(dk_less)], usable).enable(&[group, id!(dk_more)], usable);
}

fn place<T: PartialEq>(list: &[T], v: Option<T>) -> Option<usize> { v.and_then(|v| list.iter().position(|x| *x == v)) }

fn title_case(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn rate(hz: f64) -> String { quantity(hz, 3, "Sa/s", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., "")]) }

fn points(n: usize) -> String {
    if n >= 10_000 { quantity(n as f64, 3, "pts", &[(1e6, "M"), (1e3, "k")]) } else { format!("{n} pts") }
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

fn source_name(source: TriggerSource) -> String {
    match source {
        TriggerSource::Channel(ch) => format!("CH{}", ch.number()),
        TriggerSource::Digital(n) => format!("D{n}"),
        TriggerSource::Reference(n) => format!("Ref {n}"),
    }
}

fn trigger_text(t: &TriggerSettings) -> String {
    let edge = match t.slope { TriggerSlope::Rising => "↑", TriggerSlope::Falling => "↓", TriggerSlope::Either => "↕" };
    format!("{} {edge}  {}", source_name(t.source), volts(t.level_volts, 3))
}

fn probe_name(s: &Instrument, ch: Channel) -> String { s.probe(ch).map_or_else(|| "—".into(), signal_panel::probe_text) }

/// The controllers the dock offers: those the traffic was for, then others of the protocol.
pub(crate) fn controllers(bus: &bus_panel::Inspector) -> Vec<(DisplayControllerSpec, String)> {
    let mut list: Vec<_> = bus.displays.iter().map(|d| (d.spec, bus_display::evidence(d))).collect();
    for spec in bus_display::choices(bus.config.protocol) {
        if !list.iter().any(|c| c.0.name() == spec.name() && c.0.geometry() == spec.geometry()) { list.push((spec, String::new())); }
    }
    list.truncate(CONTROLLERS.len());
    list
}

/// Gives a new bench the colours and names that stay as long as it does.
pub(crate) fn prepare(cx: &mut Cx, shell: &WidgetRef) {
    let theme = inst(cx).theme;
    let caption = app_display::draws_mac_caption(cx);
    for id in LISTS {
        if let Some(mut view) = shell.view(cx, &[id]).borrow_mut() { view.set_optimize(cx, view::ViewOptimize::DrawList); }
    }
    let ui = &mut shell.ui(cx);
    ui.show(id!(dk_window_keys), caption);
    for (ch, row) in CHANNEL_ROWS.into_iter().enumerate() {
        let lead = Ink::Lead(ch).color(theme);
        tint(ui, &[row, id!(dk_on)], id!(accent), lead);
        ui.text(&[row, id!(dk_title)], format_args!("CH{}", ch + 1));
        for group in [id!(dk_channel), id!(dk_math_a), id!(dk_math_b), id!(dk_source), id!(dk_fra_a), id!(dk_fra_b), id!(dk_replay_source)] {
            tint(ui, &[group, PICKS[ch]], id!(accent), lead);
        }
    }
    let rows = [(id!(dk_math), "MATH", MATH), (id!(dk_logic), "LA  D0–D15", LOGIC), (id!(dk_i2c), "I2C", LOGIC), (id!(dk_spi), "SPI", LOGIC),
        (id!(dk_uart), "UART", LOGIC), (id!(dk_other_bus), "", LOGIC), (id!(dk_usb), "USB", USB), (id!(dk_afg), "AFG GEN OUT", AFG)];
    for (row, title, lead) in rows {
        tint(ui, &[row, id!(dk_on)], id!(accent), Ink::Lead(lead).color(theme));
        ui.text(&[row, id!(dk_title)], title);
    }
    for group in [id!(dk_bits_low), id!(dk_bits_high)] {
        for key in &PICKS[..8] { tint(ui, &[group, *key], id!(accent), Ink::Lead(LOGIC).color(theme)); }
    }
    for (row, name) in REF_ROWS.into_iter().zip(["Ref A", "Ref B"]) { ui.text(&[row, id!(dk_title)], name); }
    for (key, protocol) in PICKS.into_iter().zip(Protocol::ALL) { ui.text(&[id!(dk_protocol), key], protocol.name()); }
    for (key, view) in VIEW_ROWS.into_iter().zip(Preset::ALL) { ui.text(&[key, id!(dk_open)], view.label()); }
    for (key, choice) in THEMES.into_iter().zip(Theme::ALL) {
        let palette = choice.palette();
        tint(ui, &[key], id!(base), palette.surface);
        tint(ui, &[key], id!(wave), palette.ch1);
        ui.text(key, title_case(choice.name()));
    }
    let leads = [Ink::Lead(0), Ink::Lead(0), Ink::Lead(0), Ink::Lead(1), Ink::Lead(MATH), Ink::Lead(LOGIC)];
    for (kpi, ink) in KPIS.into_iter().zip(leads) { tint(ui, &[kpi, id!(dk_bar)], id!(color), ink.color(theme)); }
    dot(ui, id!(dk_packet_dot), Ink::Lead(LOGIC), theme);
    // The instrument reads no acquisition mode back, so none can be shown or chosen.
    pick_if(ui, id!(dk_acquire), 4, None, false);
}

impl App {
    pub(super) fn show_bench(&mut self, cx: &mut Cx) {
        let shell = self.bench.shell.clone();
        let width = self.ui.window(cx, ids!(main_window)).get_inner_size(cx).x;
        let s = inst(cx);
        let desk = &s.desk;
        let (rail, inspector, dock, ribbon) = (desk.rail_shown(), desk.inspector_shown(), desk.dock_shown(), desk.ribbon_shown());
        let (mixed, cursors, tab, folded) = (desk.space == Space::Mixed, s.cursors.mode_name(), desk.tab, desk.folded);
        let ui = &mut shell.ui(cx);
        ui.show(id!(dk_rail), rail).show(id!(dk_inspector), inspector).show(id!(dk_dock), dock).show(id!(dk_ribbon), ribbon)
            .show(id!(dk_packet_pane), mixed).show(id!(dk_cursor_bar), cursors != "off");
        for (i, id) in SECTIONS.into_iter().enumerate() {
            let open = folded & 1 << i == 0;
            ui.active(&[id, id!(dk_fold)], open).show(&[id, id!(dk_body)], open);
        }
        let room = Room::of(width - if rail { 228. } else { 0. } - if inspector { 296. } else { 0. });
        let roomy = room == Room::Wide;
        if self.bench.room != Some(room) {
            self.bench.room = Some(room);
            let ui = &mut shell.ui(cx);
            ui.show(id!(dk_packet_hint), roomy).show(id!(dk_last_reading), room > Room::Tight).show(id!(dk_dock_close), room > Room::Tight);
            for (tab, (wide, narrow)) in PICKS.into_iter().zip(DOCK_TABS) { ui.text(&[id!(dk_dock_tabs), tab], if roomy { wide } else { narrow }); }
            for (id, widths) in DOCK_KEYS { shell.view(cx, &[id]).set_walk(cx, Walk::fixed(widths[room as usize], 22.)); }
            shell.redraw(cx);
        }
        self.show_toolbar(cx, &shell, width);
        self.show_center(cx, &shell, cursors, mixed, roomy);
        if ribbon { self.show_ribbon(cx, &shell, roomy); }
        if rail { show_rail(cx, &shell); }
        if inspector {
            let ui = &mut shell.ui(cx);
            pick(ui, id!(dk_tabs), 5, Some(tab as usize));
            for (i, page) in PAGES.into_iter().enumerate() { ui.show(page, i == tab as usize); }
            match tab {
                Tab::Input => show_input(cx, &shell),
                Tab::Trigger => show_trigger(cx, &shell),
                Tab::Decode => show_decode(cx, &shell),
                Tab::Bench => show_tools(cx, &shell),
                Tab::System => show_system(cx, &shell),
            }
        }
        if dock { self.show_dock(cx, &shell); }
        self.show_foot(cx, &shell);
    }

    fn show_toolbar(&self, cx: &mut Cx, shell: &WidgetRef, width: f64) {
        let s = inst(cx);
        let (theme, fps, space) = (s.theme, s.display_fps, s.desk.space);
        let frame = s.frame();
        let link = link_state(s, frame.is_some());
        let on: Vec<_> = CHANNELS.into_iter().filter(|ch| s.snapshot.as_ref().and_then(|s| s.channel_enabled).is_some_and(|m| m[ch.index()])).map(|ch| ch.number().to_string()).collect();
        let identity = match &frame {
            Some(f) if width >= IDENTITY_WIDTH => format!("DHO924S · {} · {} · CH {}", rate(f.adc_sample_rate_hz), points(memory(f)), on.join(" ")),
            _ => "DHO924S".into(),
        };
        // A narrower window drops the instrument's name and the frame rate.
        let named = width >= DESKTOP_WIDTH;
        let panes = [s.desk.rail_shown(), s.desk.dock_shown(), s.desk.inspector_shown()];
        let horizontal = s.snapshot.as_ref().and_then(|s| s.setup.horizontal);
        let trigger = s.trigger();
        let (cursors, ribbon) = (s.cursors.mode_name() != "off", s.desk.ribbon);
        let (word, ink) = state_word(trigger.map(|t| t.status));
        let transport = trigger.map(|t| match (t.status, t.sweep) { (TriggerStatus::Stopped, _) => 1, (_, TriggerSweep::Single) => 2, _ => 0 });
        let ui = &mut shell.ui(cx);
        dot(ui, id!(dk_live), link.1, theme);
        ui.text_or_hide(id!(dk_identity), named.then_some(identity)).text(id!(dk_theme_next), title_case(theme.name())).text_or_hide(id!(dk_fps), named.then(|| format!("{fps:.0} FPS")));
        pick(ui, id!(dk_space), 4, Some(space as usize));
        for (id, on) in [id!(dk_show_rail), id!(dk_show_dock), id!(dk_show_inspector)].into_iter().zip(panes) { ui.active(id, on); }
        stepper(ui, id!(dk_time), horizontal.map(|h| format!("{}/div", seconds(h.0, 3))));
        stepper(ui, id!(dk_delay), horizontal.map(|h| delay_text(h.1)));
        pick(ui, id!(dk_transport), 4, transport);
        ui.active(id!(dk_cursors), cursors).active(id!(dk_measure), ribbon)
            .show(id!(dk_acquire_row), width >= ACQUIRE_WIDTH)
            .text(id!(dk_pill), word)
            .text_or_hide(id!(dk_pill_text), trigger.filter(|_| width >= PILL_WIDTH).map(|t| trigger_text(&t)));
        dot(ui, id!(dk_pill_dot), ink, theme);
    }

    fn show_center(&self, cx: &mut Cx, shell: &WidgetRef, cursors: &'static str, mixed: bool, roomy: bool) {
        let s = inst(cx);
        let theme = s.theme;
        let ch = s.selected_channel();
        let mask = s.snapshot.as_ref().and_then(|s| s.channel_enabled).unwrap_or([false; 4]);
        let group = s.group_mask(ch);
        let shown: Vec<_> = CHANNELS.into_iter().filter(|c| mask[c.index()] && (s.desk.space == Space::Quad || group & 1 << c.index() != 0))
            .map(|c| format!("CH{}", c.number())).collect();
        let setup = s.channel_setup(ch);
        let frame = s.channel_frames()[ch.index()].clone();
        let mut text = match (setup, &frame) {
            (Some((_, _, coupling)), Some(f)) => {
                let frequency = f.timing().ok().map_or_else(|| "no period".into(), |t| hertz(t.frequency_hz));
                format!("CH{}  {}/div · {} · {frequency} · {}pp", ch.number(), amount(f.volts_per_div, 3, f.unit), coupling.token(), amount(f.max_volts - f.min_volts, 3, f.unit))
            }
            _ if !mask[ch.index()] => format!("CH{} is off", ch.number()),
            _ => "Waiting for waveform".into(),
        };
        if let Some(record) = s.history_record() { text = format!("Record {record} · {text}"); }
        let view = place(&VIEWS, Some(s.preset(ch)).and_then(|p| if let Preset::Wave(mode) = p { Some(mode) } else { None }));
        let maximized = s.desk.maximized;
        let cursor = s.cursor_text();
        let (protocol, bus) = (s.bus.config, s.desk.bus);
        let traffic = if !bus { "Decode is off: switch a protocol on in the outliner".into() }
            else if s.bus.readings.is_empty() { s.bus.message.clone() } else { bus_measure::summary(&s.bus.readings) };
        let ui = &mut shell.ui(cx);
        dot(ui, id!(dk_head_dot), Ink::Lead(ch.index()), theme);
        ui.text(id!(dk_head_title), if shown.is_empty() { "No channel on".into() } else { shown.join(" + ") }).text(id!(dk_head_text), if roomy { text } else { String::new() }).active(id!(dk_maximize), maximized);
        pick(ui, id!(dk_view), VIEWS.len(), view);
        if mixed {
            ui.text(id!(dk_packet_title), protocol.protocol.name()).text(id!(dk_packet_text), traffic);
            ui.at(id!(dk_packets)).redraw(ui.cx);
        }
        if cursors != "off" {
            pick(ui, id!(dk_cursor_axis), 2, Some(usize::from(cursors == "voltage")));
            let (a, b, delta) = cursor.map_or((None, None, String::new()), |([a, b], delta)| (Some(a), Some(b), delta));
            stepper(ui, id!(dk_cursor_a), a);
            stepper(ui, id!(dk_cursor_b), b);
            ui.text(id!(dk_cursor_delta), delta);
        }
    }

    fn show_ribbon(&self, cx: &mut Cx, shell: &WidgetRef, roomy: bool) {
        let math = self.panel.widget(cx, ids!(plot)).borrow::<plot::DsoPlot>().and_then(|p| p.math_span(MATH_VIEW));
        let s = inst(cx);
        let frames = s.channel_frames();
        let config = s.math(MATH_VIEW);
        let [one, two] = [0, 1].map(|i| frames[i].as_deref());
        let span = |f: Option<&Frame>| f.map(|f| amount(f.max_volts - f.min_volts, 4, f.unit));
        let bus = s.bus.readings.first().filter(|_| s.desk.bus);
        let logic = s.capture.as_ref().map(|c| c.logic());
        let cells: [(String, Option<String>); 6] = [
            ("CH1 Freq".into(), one.and_then(|f| f.timing().ok()).map(|t| hertz(t.frequency_hz))),
            ("CH1 Vpp".into(), span(one)),
            ("CH1 Vrms".into(), one.map(|f| amount(f.rms_volts, 4, f.unit))),
            ("CH2 Vpp".into(), span(two)),
            (if roomy { format!("MATH  {}", plot::math_text(&config)) } else { "MATH".into() }, if config.enabled { math.map(|(v, unit)| format!("{}pp", amount(v, 4, unit))) } else { Some("Off".into()) }),
            match bus {
                Some((name, value)) => (format!("{}  {name}", s.bus.config.protocol.name()), Some(value.clone())),
                None => ("LA / Bus".into(), logic.and_then(|l| match l.enabled {
                    Some(true) => l.trace.as_ref().map(|t| if roomy { format!("{} lines · {}", l.lines.count_ones(), points(t.words.len())) } else { format!("{} lines", l.lines.count_ones()) }),
                    Some(false) => Some("Off".into()),
                    None => None,
                })),
            },
        ];
        let ui = &mut shell.ui(cx);
        for (id, (title, text)) in KPIS.into_iter().zip(cells) {
            ui.text(&[id, id!(dk_title)], title);
            value(ui, id, OrDash(text));
        }
    }

    fn show_foot(&self, cx: &mut Cx, shell: &WidgetRef) {
        let recent = self.last_error.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(6)).map(|(_, e)| e.clone());
        let s = inst(cx);
        let theme = s.theme;
        let frame = s.frame();
        let link = link_state(s, frame.is_some());
        let trigger = s.trigger();
        let (word, ink) = state_word(trigger.map(|t| t.status));
        let rate = frame.as_deref().map(|f| format!("{} · {}", rate(f.adc_sample_rate_hz), points(memory(f))));
        let ui = &mut shell.ui(cx);
        dot(ui, id!(dk_foot_dot), link.1, theme);
        ui.text(id!(dk_foot_link), link.0).text(id!(dk_foot_state), word)
            .text(id!(dk_foot_trigger), OrDash(trigger.map(|t| trigger_text(&t))))
            .text(id!(dk_foot_rate), OrDash(rate));
        color_text(ui, &[id!(dk_foot_state)], ink, theme);
        let saved = recent.as_ref().is_some_and(|text| text.starts_with("Saved "));
        color_text(ui, &[id!(dk_foot_note)], if saved { Ink::Good } else { Ink::Bad }, theme);
        ui.text(id!(dk_foot_note), recent.unwrap_or_default());
    }

    fn show_dock(&mut self, cx: &mut Cx, shell: &WidgetRef) {
        let run = splash_api::BenchRun::current(cx);
        let s = inst(cx);
        let tab = s.desk.dock_tab;
        let ui = &mut shell.ui(cx);
        pick(ui, id!(dk_dock_tabs), 4, Some(tab as usize));
        for (i, (body, tools)) in BODIES.into_iter().enumerate() { ui.show(body, i == tab as usize).show(tools, i == tab as usize); }
        match tab {
            DockTab::Log => {
                let s = inst(cx);
                let filter = s.desk.filter;
                let stamp = Some((s.desk.log.revision, filter));
                let on = s.desk.bus;
                pick(&mut shell.ui(cx), id!(dk_filter), 5, place(&Filter::ALL, Some(filter)));
                let empty = if !on { "Switch a protocol on in the outliner to log its frames" } else { "Waiting for decoded frames" };
                // A row's text is made only when the log has new lines.
                if self.bench.logged != stamp || inst(cx).desk.log.is_empty() {
                    self.bench.logged = stamp;
                    let rows = inst(cx).desk.log.lines(filter).map(|line| {
                        let ink = if line.bad { Ink::Bad } else { Ink::Plain };
                        vec![cell(line.number.to_string(), Ink::Dim), cell(seconds(line.time, 4), Ink::Muted), cell(line.protocol.name(), Ink::Lead(LOGIC)),
                            cell(line.frame, ink), cell(line.payload.as_str(), ink), cell(line.status, if line.bad { Ink::Bad } else { Ink::Good })]
                    }).collect();
                    show_table(cx, shell, id!(dk_log), &LOG_COLUMNS, rows, false, empty);
                }
            }
            DockTab::Statistics => show_statistics(cx, shell),
            DockTab::Display => show_display(cx, shell),
            DockTab::Bench => {
                let s = inst(cx);
                let run = run.filter(|run| !s.desk.bench_cleared || run.running());
                let running = run.as_ref().is_some_and(|run| run.running());
                let rows = run.as_ref().map_or_else(Vec::new, |run| run.checks()).into_iter().map(|c| {
                    let number = |v: f64| format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_owned();
                    let limits = match (c.min.is_finite(), c.max.is_finite()) {
                        (true, true) => format!("{} … {}", number(c.min), number(c.max)),
                        (false, true) => format!("< {}", number(c.max)),
                        (true, false) => format!("> {}", number(c.min)),
                        _ => "—".into(),
                    };
                    vec![cell(c.name, Ink::Plain), cell(format!("{} {}", number(c.measured), c.unit), Ink::Plain), cell(limits, Ink::Muted),
                        if c.passed { cell("Pass", Ink::Good) } else { cell("Fail", Ink::Bad) }]
                }).collect();
                let note = run.map_or_else(|| "Loopback · GEN OUT stays off".into(), |run| run.summary());
                let ui = &mut shell.ui(cx);
                ui.text(id!(dk_script), SCRIPT).text(id!(dk_script_note), note)
                    .text(id!(dk_script_run), if running { "Cancel" } else { "Run" }).active(id!(dk_script_run), running);
                show_table(cx, shell, id!(dk_checks), &CHECK_COLUMNS, rows, true, "Run measures a simulated loopback, not the scope");
            }
        }
    }
}

/// The samples behind the display: the RAW page when there is one.
fn memory(f: &Frame) -> usize { f.phase_raw.as_ref().map_or(f.samples.len(), |r| r.samples.len()) }

fn delay_text(delay: f64) -> String { if delay == 0. { "0 s".into() } else { seconds(delay, 4) } }

/// The connection in a word or two.
fn link_state(s: &Instrument, live: bool) -> (String, Ink) {
    if live { return (if s.viewer { "Live stream" } else { "Connected" }.into(), Ink::Good); }
    let status = s.status().split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    let status = if status.is_empty() { "Waiting for the scope".into() } else { status };
    (status, if s.capture.is_none() { Ink::Bad } else { Ink::Warn })
}

fn show_table(cx: &mut Cx, shell: &WidgetRef, id: LiveId, columns: &'static [Column], rows: Vec<Vec<desktop_widgets::Cell>>, from_top: bool, empty: &str) {
    let table = shell.widget(cx, &[id]);
    if let Some(mut table) = table.borrow_mut::<DsoDeskTable>() { table.show(cx, columns, rows, from_top, empty); };
}

fn show_rail(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let theme = s.theme;
    let mask = s.snapshot.as_ref().and_then(|s| s.channel_enabled);
    let selected = s.selected_channel();
    let tab = s.desk.inspector_shown().then_some(s.desk.tab);
    let channels = CHANNELS.map(|ch| s.channel_setup(ch).map(|(scale, _, coupling)| {
        let filter = s.prefilter_badge(ch).map_or_else(String::new, |f| format!(" · {f}"));
        format!("{}/div · {} · {}{filter}", volts(scale, 3), coupling.token(), probe_name(s, ch))
    }));
    let math = s.math(MATH_VIEW);
    let math_note = if math.op.uses_b() && math.delay_b_s != 0. { format!("{} · B {}", plot::math_text(&math), seconds(math.delay_b_s, 3)) } else { plot::math_text(&math) };
    let logic = s.capture.as_ref().map(|c| c.logic());
    let waiting = if s.desk.needs_logic() { "Waiting for readback" } else { "Read while in use" };
    let (la_on, lines) = logic.as_ref().map_or((None, 0), |l| (l.enabled, l.lines));
    let la_note = logic.as_ref().map(|l| match (l.probe, &l.trace) {
        (Some(false), _) => "No probe on the LA port".into(),
        (_, Some(t)) if l.enabled == Some(true) => format!("{} lines · {}", l.lines.count_ones(), rate(1. / t.x_increment)),
        _ => l.thresholds.map_or_else(|| waiting.into(), |v| format!("{} · {}", volts(v[0], 2), volts(v[1], 2))),
    });
    let (config, decoding) = (s.bus.config, s.desk.bus);
    let setups = BUS_ROWS.map(|(row, protocol)| (row, protocol, s.bus.setup(protocol)));
    let traffic = s.bus.readings.first().map(|r| r.1.clone());
    let usb = s.usb_gadget.open;
    let generator = s.generator_settings();
    let refs = [0, 1].map(|i| s.raw.refs.slots[i].as_ref().map(|r| format!("CH{} · {}", r.channel.number(), volts(r.scale, 3))));
    let shown = s.desk.refs;
    let ui = &mut shell.ui(cx);
    for (i, row) in CHANNEL_ROWS.into_iter().enumerate() {
        let on = mask.map(|m| m[i]);
        tint(ui, &[row, id!(dk_bar)], id!(color), if on == Some(true) { Ink::Lead(i) } else { Ink::Rim }.color(theme));
        color_text(ui, &[row, id!(dk_title)], if on == Some(true) { Ink::Lead(i) } else { Ink::Muted }, theme);
        let usable = channels[i].is_some();
        ui.active(&[row, id!(dk_open)], tab == Some(Tab::Input) && selected.index() == i)
            .active(&[row, id!(dk_on)], on == Some(true)).enable(&[row, id!(dk_on)], on.is_some())
            .text(&[row, id!(dk_sub)], OrDash(channels[i].as_ref()))
            .enable(&[row, id!(dk_less)], usable).enable(&[row, id!(dk_more)], usable);
    }
    let mut line = |row: LiveId, lead: usize, on: Option<bool>, note: String, open: bool| {
        let lit = on == Some(true);
        tint(ui, &[row, id!(dk_bar)], id!(color), if lit { Ink::Lead(lead) } else { Ink::Rim }.color(theme));
        ui.active(&[row, id!(dk_open)], open).active(&[row, id!(dk_on)], lit).enable(&[row, id!(dk_on)], on.is_some()).text(&[row, id!(dk_sub)], note);
    };
    line(id!(dk_math), MATH, Some(math.enabled), math_note, false);
    line(id!(dk_logic), LOGIC, la_on, la_note.unwrap_or_else(|| "—".into()), false);
    for (row, protocol, setup) in setups {
        let on = decoding && config.protocol == protocol;
        let note = traffic.clone().filter(|_| on).map_or_else(|| setup.input_label(), |t| format!("{t} · {}", setup.input_label()));
        line(row, LOGIC, Some(on), note, tab == Some(Tab::Decode) && config.protocol == protocol);
    }
    let other = !BUS_ROWS.iter().any(|(_, protocol)| *protocol == config.protocol);
    if other { line(id!(dk_other_bus), LOGIC, Some(decoding), config.input_label(), tab == Some(Tab::Decode)); }
    line(id!(dk_usb), USB, Some(usb), if usb { "Device open" } else { "Device closed" }.into(), false);
    line(id!(dk_afg), AFG, generator.map(|g| g.on), generator.map_or_else(|| "No output readback".into(), |g| format!("{} · {} · {}pp", generator::WAVES[g.wave].1, hertz(g.hz), volts(g.vpp, 3))),
        tab == Some(Tab::Bench));
    ui.show(id!(dk_other_bus), other).text(&[id!(dk_other_bus), id!(dk_title)], config.protocol.name())
        .text(&[id!(dk_sec_buses), id!(dk_note)], format_args!("{} decoders", Protocol::ALL.len()))
        .text(&[id!(dk_sec_analog), id!(dk_note)], format_args!("{} on", mask.map_or(0, |m| m.iter().filter(|on| **on).count())));
    for (i, key) in PICKS.into_iter().take(16).enumerate() {
        let (group, key) = if i < 8 { (id!(dk_bits_low), key) } else { (id!(dk_bits_high), PICKS[i - 8]) };
        ui.active(&[group, key], lines & 1 << i != 0).enable(&[group, key], la_on.is_some());
    }
    for ((row, stored), on) in REF_ROWS.into_iter().zip(refs).zip(shown) {
        ui.active(&[row, id!(dk_on)], on).enable(&[row, id!(dk_on)], stored.is_some())
            .text(&[row, id!(dk_save)], if stored.is_some() { "Clear" } else { "Save" })
            .text(&[row, id!(dk_sub)], stored.as_deref().unwrap_or("Empty"));
    }
}

fn show_input(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let (theme, ch) = (s.theme, s.selected_channel());
    let on = s.snapshot.as_ref().and_then(|s| s.channel_enabled).map(|m| m[ch.index()]);
    let setup = s.channel_setup(ch);
    let frame = s.channel_frames()[ch.index()].clone();
    let unit = frame.as_ref().map_or(MathUnit::Volts, |f| f.unit);
    let options = s.snapshot.as_ref().map_or_else(Default::default, |s| s.setup.options[ch.index()]);
    let (probe, config, problem) = (s.probe(ch), s.prefilter(ch), s.prefilter_problem(ch));
    let math = s.math(MATH_VIEW);
    let (set, view) = (s.swipe_sets[ch.index()], s.preset(ch));
    let reading = frame.as_deref().map(|f| dc_readout(Some(f)).0).filter(|v| v != "—");
    let filter = Prefilter::of(config.kind);
    let ui = &mut shell.ui(cx);
    pick(ui, id!(dk_channel), 4, Some(ch.index()));
    tint(ui, &[id!(dk_enabled)], id!(accent), Ink::Lead(ch.index()).color(theme));
    ui.active(id!(dk_enabled), on == Some(true)).enable(id!(dk_enabled), on.is_some())
        .text(id!(dk_enabled_text), match on { Some(true) => "Input on", Some(false) => "Input off", None => "Waiting for readback" })
        .text(id!(dk_reading), reading.map_or_else(String::new, |v| format!("mean {v}")));
    stepper(ui, id!(dk_vdiv), setup.map(|v| amount(v.0, 3, unit)));
    stepper(ui, id!(dk_offset), setup.map(|v| if v.1 == 0. { "0 V".into() } else { amount(v.1, 4, unit) }));
    pick_if(ui, id!(dk_coupling), 3, place(&COUPLINGS, setup.map(|v| v.2)), setup.is_some());
    pick(ui, id!(dk_probe), 4, probe.and_then(|p| PROBES.iter().position(|(kind, value)| *kind == p.kind() && (value - p.value()).abs() < 1e-6 * value)));
    pick(ui, id!(dk_bandwidth), 2, place(&BANDWIDTHS, options.bandwidth));
    pick(ui, id!(dk_prefilter), 4, place(&PREFILTERS, Some(filter)));
    pick(ui, id!(dk_prefilter_more), 4, place(&PREFILTERS_MORE, Some(filter)));
    for ((row, group), number) in [(id!(dk_corner_row), id!(dk_corner)), (id!(dk_corner2_row), id!(dk_corner2))].into_iter().zip(numbers(config)) {
        ui.show(row, number.is_some());
        if let Some((name, text)) = number {
            ui.text(&[row, id!(dk_name)], name);
            value(ui, group, text);
        }
    }
    ui.text_or_hide(id!(dk_prefilter_note), problem);
    let op = plot::MATH_OPS.iter().position(|op| *op == math.op).filter(|_| math.enabled);
    pick(ui, id!(dk_math_op), 4, op.filter(|i| *i < 4));
    pick(ui, id!(dk_math_more), 3, op.filter(|i| *i >= 4).map(|i| i - 4));
    pick(ui, id!(dk_math_a), 4, Some(math.source_a.into()));
    pick_if(ui, id!(dk_math_b), 4, Some(math.source_b.into()), math.op.uses_b());
    stepper(ui, id!(dk_math_delay), math.op.uses_b().then(|| delay_text(math.delay_b_s)));
    ui.text(&[id!(dk_sec_math), id!(dk_note)], if math.enabled { "On" } else { "Off" })
        .text(&[id!(dk_sec_views), id!(dk_note)], format_args!("{} of 10 in the set", set.views().len()));
    for (row, preset) in VIEW_ROWS.into_iter().zip(Preset::ALL) {
        let place = set.position(preset);
        ui.active(&[row, id!(dk_open)], view == preset).active(&[row, id!(dk_in)], place.is_some())
            .text(&[row, id!(dk_in)], place.map_or_else(|| "+".into(), |i| (i + 1).to_string()));
    }
}

fn show_trigger(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let theme = s.theme;
    let trigger = s.trigger();
    let setup = s.snapshot.as_ref().map_or_else(Default::default, |s| (s.setup.trigger_family.family, s.setup.trigger_path));
    let delay = s.snapshot.as_ref().and_then(|s| s.setup.horizontal).map(|h| h.1);
    let (family, path) = setup;
    let (word, ink) = state_word(trigger.map(|t| t.status));
    let source = trigger.and_then(|t| if let TriggerSource::Channel(ch) = t.source { Some(ch.index()) } else { None });
    let sweep = |v| match v { TriggerSweep::Auto => "Auto sweep", TriggerSweep::Normal => "Normal sweep", TriggerSweep::Single => "Single shot", TriggerSweep::FreeRun => "Free run" };
    let ui = &mut shell.ui(cx);
    dot(ui, id!(dk_state_dot), ink, theme);
    ui.text(id!(dk_state), word).text(id!(dk_state_level), trigger.map_or_else(String::new, |t| volts(t.level_volts, 4)))
        .text(id!(dk_state_note), trigger.map_or_else(|| "Waiting for the trigger readback".into(), |t| format!("{} on {}", sweep(t.sweep), source_name(t.source))));
    pick(ui, id!(dk_sweep), 4, place(&SWEEPS, trigger.map(|t| t.sweep)));
    pick(ui, id!(dk_source), 4, source);
    let family_at = family.and_then(|f| trigger_panel::FAMILIES.iter().position(|v| v.1 == f));
    for (row, group) in [id!(dk_family0), id!(dk_family1), id!(dk_family2)].into_iter().enumerate() {
        pick(ui, group, 4, family_at.filter(|i| i / 4 == row).map(|i| i % 4));
    }
    pick(ui, id!(dk_slope), 3, place(&SLOPES, trigger.map(|t| t.slope)));
    stepper(ui, id!(dk_level), trigger.map(|t| volts(t.level_volts, 4)));
    let edge = family.is_none_or(|f| f == Family::Edge);
    pick_if(ui, id!(dk_path), 4, path.coupling.filter(|_| edge).and_then(|c| trigger_panel::COUPLINGS.iter().position(|v| v.1 == c)), path.coupling.is_some() && edge);
    pick_if(ui, id!(dk_noise), 2, path.noise.map(usize::from), path.noise.is_some());
    stepper(ui, id!(dk_holdoff), path.holdoff.map(|t| if t == 0. { "Off".into() } else { seconds(t, 4) }));
    stepper(ui, id!(dk_position), delay.map(delay_text));
}

/// Three values in one reading leave no room for their names, so the section's note has them.
const SPREAD: &str = " min · avg · max";

fn show_decode(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let c = s.bus.config;
    let threshold = if c.uses_analog() { Some(f64::from(s.bus.level().0)) }
        else { s.capture.as_ref().and_then(|v| v.logic().thresholds).map(|v| v[s.bus_pod()]) };
    let (busy, on) = (s.bus.busy(), s.desk.bus);
    let (readings, message, screen) = (s.bus.readings.clone(), s.bus.message.clone(), s.bus.screen.clone());
    let found = s.bus.displays.first().map(|d| (bus_display::candidate_text(d), bus_display::evidence(d)));
    let drives = !bus_display::choices(c.protocol).is_empty();
    let spec = c.protocol.spec();
    let ui = &mut shell.ui(cx);
    pick(ui, id!(dk_protocol), 23, Protocol::ALL.iter().position(|p| *p == c.protocol));
    pick(ui, id!(dk_lines), 2, Some(usize::from(c.uses_analog())));
    stepper(ui, id!(dk_threshold), threshold.map(|v| volts(v, 3)));
    for (i, row) in PIN_ROWS.into_iter().enumerate() {
        let pin = spec.pins.get(i);
        ui.show(row, pin.is_some());
        if let Some(pin) = pin {
            ui.text(&[row, id!(dk_title)], pin.name);
            value(ui, row, c.pins[i].label());
        }
    }
    for (i, row) in [id!(dk_params0), id!(dk_params1), id!(dk_params2)].into_iter().enumerate() { ui.show(row, spec.params.len() > 2 * i); }
    for (i, key) in PARAMS.into_iter().enumerate() { ui.text_or_hide(key, spec.params.get(i).map(|p| p.text(c.params[i]))); }
    ui.text_or_hide(id!(dk_bus_note), (spec.pins.len() > PIN_ROWS.len()).then(|| format!("{} more lines in the Touch layout: Logic, Bus decode", spec.pins.len() - PIN_ROWS.len())));
    let (title, note) = match (found, &screen) {
        (Some(found), _) => found,
        (None, Some(screen)) => (bus_display::spec_text(&screen.spec), screen.text()),
        (None, None) if drives => ("No display recognised yet".into(), "Auto-Detect reads the captured traffic".into()),
        _ => ("No display on this protocol".into(), "I2C, SPI, parallel and WS2812 drive displays".into()),
    };
    ui.text(id!(dk_found), title).text(id!(dk_found_note), note)
        .enable(id!(dk_detect), drives).enable(id!(dk_apply), drives)
        .text(&[id!(dk_sec_summary), id!(dk_note)], if !on { "Decode off" } else if busy { "Decoding" }
            else if readings.iter().any(|r| r.0.ends_with(SPREAD)) { "widths: min · avg · max" } else { "" });
    for (i, row) in READS.into_iter().enumerate() {
        let reading = readings.get(i);
        ui.show(row, reading.is_some());
        if let Some((name, text)) = reading {
            ui.text(&[row, id!(dk_title)], name.trim_end_matches(SPREAD));
            value(ui, row, text);
        }
    }
    ui.text_or_hide(id!(dk_summary_note), (!message.is_empty()).then_some(message));
}

fn show_tools(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let generator = s.generator_settings();
    let writable = s.capture.as_ref().is_some_and(Capture::can_control) && generator.is_some();
    let [a, b] = s.fra.inputs.map(Channel::index);
    let last = s.fra.points().get(s.fra.selected()).copied();
    let (count, fra_message) = (s.fra.points().len(), s.fra.message().to_owned());
    // Where the curve falls 3 dB below its first point.
    let corner = s.fra.points().first().and_then(|first| s.fra.points().iter().find(|p| p.gain_db <= first.gain_db - 3.)).map(|p| p.frequency);
    let (source, slot, question) = s.replay_choice();
    let (_, _, message, plan, stage, drive) = s.replay.status();
    let record = s.replay.record.as_ref().map(|r| format!("CH{} · {} samples", r.channel.number(), r.data.samples.len()));
    let drives = s.capture.as_ref().and_then(Capture::fixture_route).is_some();
    let idle = !s.replay.holds_output();
    let ui = &mut shell.ui(cx);
    let wave = generator.map(|g| g.wave);
    pick_if(ui, id!(dk_wave), 4, wave.filter(|w| *w < 4), writable);
    pick_if(ui, id!(dk_wave_more), 3, wave.filter(|w| *w >= 4).map(|w| w - 4), writable);
    let token = wave.map(|w| generator::WAVES[w].0);
    let g = generator.filter(|_| writable);
    stepper(ui, id!(dk_gen_hz), g.filter(|_| !matches!(token, Some("DC" | "NOIS"))).map(|g| hertz(g.hz)));
    stepper(ui, id!(dk_gen_vpp), g.filter(|_| token != Some("DC")).map(|g| format!("{}pp", volts(g.vpp, 4))));
    stepper(ui, id!(dk_gen_offset), g.map(|g| volts(g.offset, 4)));
    ui.enable(id!(dk_gen_zero), writable).show(id!(dk_gen_shape_row), matches!(token, Some("SQU" | "RAMP" | "PULS")));
    if let Some(g) = generator {
        let (name, percent) = if token == Some("RAMP") { ("Symmetry", g.symmetry) } else { ("Duty", g.duty) };
        ui.text(&[id!(dk_gen_shape_row), id!(dk_name)], name);
        value(ui, id!(dk_gen_shape), format_args!("{percent:.1} %"));
    }
    pick_if(ui, id!(dk_gen_out), 2, generator.map(|g| usize::from(g.on)), writable);
    ui.text_or_hide(id!(dk_gen_note), generator.is_none().then_some("No output readback: GEN OUT cannot be switched"))
        .text(&[id!(dk_sec_afg), id!(dk_note)], generator.map_or("", |g| if g.on { "Output on" } else { "Output off" }));
    pick(ui, id!(dk_fra_a), 4, Some(a));
    pick(ui, id!(dk_fra_b), 4, Some(b));
    ui.text(&[id!(dk_fra_last), id!(dk_title)], last.map_or_else(|| "Point".into(), |p| hertz(p.frequency)))
        .text(&[id!(dk_fra_corner), id!(dk_title)], "−3 dB")
        .text(&[id!(dk_sec_fra), id!(dk_note)], if count == 1 { "1 point".into() } else { format!("{count} points") })
        .text(id!(dk_fra_note), if fra_message.is_empty() && count == 0 { "Set a sine on the excitation, then add a point for each frequency.".into() } else { fra_message });
    value(ui, id!(dk_fra_last), last.map_or_else(|| "—".into(), |p| format!("{:+.2} dB  {:+.1}°", p.gain_db, p.phase_deg)));
    value(ui, id!(dk_fra_corner), OrDash(corner.map(hertz)));
    pick(ui, id!(dk_replay_source), 4, Some(source.index()));
    pick(ui, id!(dk_replay_slot), 4, Some(slot));
    let has = record.is_some();
    ui.enable(id!(dk_replay_capture), idle).enable(id!(dk_replay_save), has).enable(id!(dk_replay_load), idle)
        .enable(id!(dk_replay_prepare), drives && idle && plan.is_none() && has)
        .enable(id!(dk_replay_arm), stage == "Loaded")
        .enable(id!(dk_replay_stop), !idle)
        .show(id!(dk_replay_confirm), question.is_some())
        .text(&[id!(dk_sec_replay), id!(dk_note)], if idle { String::new() } else { stage });
    let note = [question.map_or_else(|| record.unwrap_or_else(|| "Capture or load a record first".into()), Into::into), message, drive]
        .into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" · ");
    ui.text(id!(dk_replay_note), note);
}

fn show_system(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let (theme, mode, display) = (s.theme, s.ui_mode, s.display_state);
    let (sync, numbers, confirm, viewer) = (s.screen_sync_enabled, s.overlays_visible, s.confirm_default, s.viewer);
    let notice = s.desk.notice.clone();
    let (address, (status, state, active), url) = s.browser_access();
    // The code opens the link while there is one, else the page on this network.
    let code = if viewer { None } else { url.or_else(|| address.clone()) };
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(mut qr) = shell.widget(cx, ids!(dk_qr)).borrow_mut::<qr_widget::DsoQrView>() { qr.set_text(cx, code.as_deref()); }
    let ui = &mut shell.ui(cx);
    for (key, choice) in THEMES.into_iter().zip(Theme::ALL) { ui.active(key, choice == theme); }
    pick(ui, id!(dk_ui_mode), 3, place(&UiMode::ALL, Some(mode)));
    pick_if(ui, id!(dk_hdmi), 3, place(&HDMI, display.map(|d| d.output)), display.is_some());
    pick_if(ui, id!(dk_lcd), 2, display.map(|d| usize::from(d.panel == PanelPower::Off)), display.is_some());
    ui.text(id!(dk_screens_note), match display {
            None => "The outputs are set on the scope itself.",
            Some(d) if !d.monitor => "HDMI unplugged",
            Some(d) => display_appearance::panel_note(d),
        })
        .active(id!(dk_sync), sync).active(id!(dk_numbers), numbers)
        .text(id!(dk_sync_note), if sync { "Paused in Desktop" } else { "Off" });
    value(ui, id!(dk_web), if viewer { "On the scope".into() } else { address.unwrap_or_else(|| "Not served".into()) });
    value(ui, id!(dk_link), status.trim_start_matches("• "));
    ui.show(id!(dk_qr_place), code.is_some())
        .text(id!(dk_link_note), if notice.is_empty() { state } else { notice })
        .text(id!(dk_link_new), if active { "New Link" } else { "Show Link" })
        .enable(id!(dk_link_new), !viewer).show(id!(dk_link_end), active)
        .show(id!(dk_reset), !confirm).show(id!(dk_reset_confirm), confirm);
}

fn show_statistics(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let mask = s.snapshot.as_ref().and_then(|s| s.channel_enabled).unwrap_or([false; 4]);
    let mut rows = Vec::new();
    for ch in CHANNELS.into_iter().filter(|ch| mask[ch.index()]) {
        let statistics = &s.statistics[ch.index()];
        for metric in Metric::TABLE_ORDER {
            let row = statistics.row(metric);
            let sum = row.summary;
            let values = [row.current.ok(), sum.map(|v| v.min), sum.map(|v| v.mean), sum.map(|v| v.max), sum.map(|v| v.deviation)];
            let peak = values.iter().flatten().fold(0.0_f64, |max, v| max.max(v.abs()));
            let (scale, unit) = measurement_panel::display_unit(metric, peak, statistics.unit);
            let mut cells = vec![cell(format!("CH{}", ch.number()), Ink::Lead(ch.index())), cell(metric.label(), Ink::Plain)];
            cells.extend(values.into_iter().enumerate().map(|(i, v)| cell(measurement_panel::cell_text(v, scale), if i == 0 { Ink::Plain } else { Ink::Muted })));
            cells.extend([cell(row.count.to_string(), Ink::Dim), cell(unit, Ink::Muted)]);
            rows.push(cells);
        }
    }
    let window = s.statistics[s.selected_channel().index()].window;
    shell.ui(cx).text(id!(dk_stats_note), format_args!("Last {window} acquisitions"));
    show_table(cx, shell, id!(dk_stats), &STATS_COLUMNS, rows, true, "Turn a channel on to measure it");
}

fn show_display(cx: &mut Cx, shell: &WidgetRef) {
    let s = inst(cx);
    let screen = s.bus.screen.clone();
    let list = controllers(&s.bus);
    let found = s.bus.displays.first().map(bus_display::candidate_text);
    let (config, message, on) = (s.bus.config, s.bus.message.clone(), s.desk.bus);
    let applied = screen.as_ref().map(|s| s.spec);
    let ui = &mut shell.ui(cx);
    ui.text(id!(dk_display_note), found.map_or_else(String::new, |f| format!("Auto-Detect: {f}")))
        .text(id!(dk_controller), applied.map_or_else(|| "None applied".into(), |spec| bus_display::spec_text(&spec)));
    for (i, row) in CONTROLLERS.into_iter().enumerate() {
        let entry = list.get(i);
        ui.show(row, entry.is_some());
        if let Some((spec, note)) = entry {
            ui.text(&[row, id!(dk_open)], bus_display::spec_text(spec)).active(&[row, id!(dk_open)], applied == Some(*spec));
            value(ui, row, note);
        }
    }
    ui.enable(id!(dk_ctl_detect), !list.is_empty()).enable(id!(dk_ctl_next), !list.is_empty());
    value(ui, id!(dk_frame_bus), format_args!("{} · {}", config.protocol.name(), config.input_label()));
    value(ui, id!(dk_frame_size), OrDash(screen.as_ref().map(|s| format!("{} × {}", s.size.0, s.size.1))));
    let hint = bus_display::hint(&config);
    ui.text(id!(dk_frame_note), match &screen {
        Some(screen) => screen.text(),
        None if !hint.is_empty() => hint.into(),
        None if !on => "Switch the protocol on in the outliner.".into(),
        None if !message.is_empty() => message,
        None => "Auto-Detect names the controller from its traffic.".into(),
    });
    if let Some(mut image) = ui.at(id!(dk_screen)).borrow_mut::<Image>() {
        // The picture keeps the display's proportions inside its frame.
        if let Some((w, h)) = screen.as_ref().map(|s| (s.size.0 as f64, s.size.1 as f64)).filter(|(w, h)| *w > 0. && *h > 0.) {
            let scale = (256. / w).min(128. / h);
            let walk = Walk::fixed(w * scale, h * scale);
            if image.walk(ui.cx).width != walk.width || image.walk(ui.cx).height != walk.height { image.walk = walk; image.redraw(ui.cx); }
        }
    }
    let image = ui.at(id!(dk_screen));
    bus_panel::show_screen(ui.cx, &image, screen.as_ref());
}
