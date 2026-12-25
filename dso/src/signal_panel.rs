//! The keys of a channel's prefilter, probe and math trace.
use super::*;
use crate::{conditioning::{numbers, stepped, Filter}, input_options::{ProbeKind, ProbeType}, plot::MATH_OPS};

const FILTER_KEYS: [LiveId; 8] = [id!(filter_off), id!(filter_notch50), id!(filter_notch60), id!(filter_lowpass),
    id!(filter_highpass), id!(filter_bandpass), id!(filter_boxcar), id!(filter_median)];
const FILTER_STEPS: [(LiveId, (bool, bool)); 4] = [(id!(filter_less_1), (false, false)), (id!(filter_more_1), (false, true)),
    (id!(filter_less_2), (true, false)), (id!(filter_more_2), (true, true))];
const FILTER_ROWS: [[LiveId; 3]; 2] = [[id!(filter_row_1), id!(filter_name_1), id!(filter_value_1)],
    [id!(filter_row_2), id!(filter_name_2), id!(filter_value_2)]];

const MATH_KEYS: [LiveId; 7] = [id!(math_sub), id!(math_add), id!(math_mul), id!(math_div), id!(math_absdiff),
    id!(math_derivative), id!(math_integral)];

const PROBE_KEYS: [(LiveId, ProbeKind, f64); 15] = [
    (id!(probe_1), ProbeKind::Voltage, 1.), (id!(probe_10), ProbeKind::Voltage, 10.),
    (id!(probe_v01), ProbeKind::Voltage, 0.1), (id!(probe_v1), ProbeKind::Voltage, 1.), (id!(probe_v10), ProbeKind::Voltage, 10.),
    (id!(probe_v50), ProbeKind::Voltage, 50.), (id!(probe_v100), ProbeKind::Voltage, 100.), (id!(probe_v1000), ProbeKind::Voltage, 1000.),
    (id!(probe_c10m), ProbeKind::Current, 0.01), (id!(probe_c100m), ProbeKind::Current, 0.1), (id!(probe_c1), ProbeKind::Current, 1.),
    (id!(probe_d10), ProbeKind::Differential, 10.), (id!(probe_d50), ProbeKind::Differential, 50.),
    (id!(probe_d100), ProbeKind::Differential, 100.), (id!(probe_d500), ProbeKind::Differential, 500.),
];
const INPUT_ROWS: [LiveId; 6] = [id!(input_volts_row), id!(input_offset_row), id!(input_coupling_row), id!(input_probe_row),
    id!(input_bandwidth_row), id!(input_links_row)];
const PROBE_ROWS: [LiveId; 5] = [id!(probe_low_row), id!(probe_high_row), id!(probe_current_row), id!(probe_diff_row), id!(probe_close_row)];

/// The probe as the key beside 1× and 10× names it.
pub(super) fn probe_text(probe: ProbeType) -> String {
    match probe {
        ProbeType::Voltage { ratio } => format!("{ratio}×"),
        ProbeType::Differential { ratio } => format!("Diff {ratio}×"),
        ProbeType::Current { volts_per_amp } if volts_per_amp < 1. => format!("{} mV/A", (volts_per_amp * 1e6).round() / 1e3),
        ProbeType::Current { volts_per_amp } => format!("{volts_per_amp} V/A"),
    }
}

impl App {
    /// A tap on one of these keys. False when it is another page's.
    pub(super) fn signal_click(&mut self, cx: &mut Cx, id: LiveId, ch: Channel) -> bool {
        let s = inst(cx);
        let config = s.prefilter(ch);
        if let Some(&(_, kind, value)) = PROBE_KEYS.iter().find(|key| key.0 == id) {
            let sent = ProbeType::new(kind, value).map_or(Ok(()), |probe| s.set_probe(ch, probe));
            s.dirty = true;
            self.probe_picker = false;
            self.report(sent);
        } else if let Some(i) = FILTER_KEYS.iter().position(|key| *key == id) {
            if Filter::of(config.kind) != Filter::ALL[i] { s.set_prefilter(ch, Filter::ALL[i].config(s.filter_rate(ch))); }
        } else if let Some((second, up)) = choice_of(&FILTER_STEPS, id) {
            s.set_prefilter(ch, stepped(config, second, up));
        } else if let Some(i) = MATH_KEYS.iter().position(|key| *key == id) {
            s.set_math(ch, |math| math.op = MATH_OPS[i]);
        } else {
            match id {
                id!(probe_more) | id!(probe_close) => { self.probe_picker = id == id!(probe_more); s.dirty = true; }
                id!(filter_harmonics) => s.set_prefilter(ch, prefilter::PrefilterConfig { harmonics: !config.harmonics, ..config }),
                id!(xy_show) | id!(math_show) => s.set_math(ch, |math| math.enabled = id == id!(math_show)),
                id!(math_delay_step) => s.next_math_delay_step(ch),
                id!(math_delay_zero) => s.set_math(ch, |math| math.delay_b_s = 0.),
                id!(math_delay_less) | id!(math_delay_more) => {
                    let moved = s.step_math_delay(ch, if id == id!(math_delay_more) { 1. } else { -1. });
                    self.report(moved);
                }
                _ => return false,
            }
        }
        true
    }

    /// `phase` while the X–Y page of the channel is open.
    pub(super) fn show_signal(&self, cx: &mut Cx, ch: Channel, phase: bool) {
        let s = inst(cx);
        let (probe, config, math) = (s.probe(ch), s.prefilter(ch), s.math(ch));
        let (badge, problem, step) = (s.prefilter_badge(ch), s.prefilter_problem(ch), s.math_delay_step(ch));
        let picker = self.probe_picker;
        let ui = &mut self.panel.ui(cx);
        for id in INPUT_ROWS { ui.show(id, !picker); }
        for id in PROBE_ROWS { ui.show(id, picker); }
        for (id, kind, value) in PROBE_KEYS { ui.active(id, probe.is_some_and(|p| p.kind() == kind && (p.value() - value).abs() < 1e-6 * value)); }
        let other = probe.filter(|p| p.kind() != ProbeKind::Voltage || ![1., 10.].contains(&p.value()));
        ui.text(id!(input_title), if picker { "Probe" } else { "Analog input" })
            .active(id!(probe_more), other.is_some())
            .text(id!(probe_more), format_args!("{} ›", other.map_or_else(|| "More".into(), probe_text)))
            .text_or_hide(id!(prefilter_badge), badge);

        for (id, filter) in FILTER_KEYS.into_iter().zip(Filter::ALL) { ui.active(id, Filter::of(config.kind) == filter); }
        for (value, [row, name, number]) in numbers(config).into_iter().zip(FILTER_ROWS) {
            ui.show(row, value.is_some());
            if let Some((title, value)) = value { ui.text(name, title).text(number, value); }
        }
        ui.text(id!(prefilter_title), format_args!("CH{} prefilter", ch.number()))
            .show(id!(filter_harmonics), config.min_window_s().is_some())
            .active(id!(filter_harmonics), config.harmonics)
            .text_or_hide(id!(filter_note), problem);

        let on = phase && math.enabled;
        for id in [id!(phase_show_row), id!(phase_x_row), id!(phase_y_row)] { ui.show(id, phase); }
        for id in [id!(math_op_row), id!(math_more_row), id!(math_delay_row)] { ui.show(id, on); }
        ui.active(id!(xy_show), !math.enabled).active(id!(math_show), math.enabled);
        if !phase { return; }
        ui.text(id!(phase_x_name), if on { "A" } else { "X input" }).text(id!(phase_y_name), if on { "B" } else { "Y input" });
        for (id, op) in MATH_KEYS.into_iter().zip(MATH_OPS) { ui.active(id, math.op == op); }
        // One-input operators have no use for B or its delay.
        let b = !on || math.op.uses_b();
        for id in PHASE_SOURCE_KEYS[1] { ui.enable(id, b); }
        for id in [id!(math_delay_step), id!(math_delay_zero), id!(math_delay_less), id!(math_delay_more)] { ui.enable(id, b); }
        ui.text(id!(math_delay), format_args!("B delay {}", if math.delay_b_s == 0. { "0 s".into() } else { seconds(math.delay_b_s, 4) }))
            .text(id!(math_delay_step), step.map_or_else(|| "Step —".into(), |step| format!("± {}", seconds(step, 3))));
    }
}
