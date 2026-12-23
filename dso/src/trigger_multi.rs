//! Controls for multi-input analog triggers. Editing a pattern channel selects
//! its threshold and state independently of the front-panel vertical dial focus.
use crate::{
    trigger_family::Family,
    trigger_qualifier::{self as q, Change, Values},
    *,
};
const PADS: [(LiveId, usize); 4] = [(id!(pat_ch1), 0), (id!(pat_ch2), 1), (id!(pat_ch3), 2), (id!(pat_ch4), 3)];
impl App {
    pub fn show_multi_trigger(&self, cx: &mut Cx, f: Option<Family>, q: Values) {
        let is = |v| f == Some(v);
        let dual = is(Family::Delay) || is(Family::SetupHold);
        let pattern = is(Family::Pattern) || is(Family::Duration);
        let primary = !pattern && !is(Family::Bus);
        let slope = matches!(f, None | Some(Family::Edge | Family::Timeout | Family::Slope | Family::Delay | Family::NthEdge));
        let open = self.trigger_secondary_open;
        let caption = match f {
            Some(Family::Delay) => "LEVEL A",
            Some(Family::SetupHold) => "DATA LEVEL",
            _ => "LEVEL",
        };
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(trig_source_label), primary)
            .show(id!(trig_source_choices), primary)
            .show(id!(trig_slope_label), slope)
            .show(id!(trig_slope_choices), slope)
            .show(id!(trig_base_level), primary && !matches!(f, Some(Family::Window | Family::Runt | Family::Slope)))
            .text(id!(trig_level_caption), caption)
            .show(id!(pattern_editor), pattern)
            .show(id!(secondary_open), dual)
            .show(id!(secondary_editor), dual && open)
            .show(id!(setup_times), is(Family::SetupHold) && !open);
        if pattern {
            let (bits, levels) = match q {
                Values::Pattern(fam, b, v) if is(fam) => (Some(b), Some(v)),
                _ => (None, None),
            };
            let bit = |i: usize| bits.map(|b| if is(Family::Duration) { b[i].min(2) } else { b[i] });
            let now = self.pattern_input;
            for (id, i) in PADS {
                let name = bit(i).map(|b| q::BIT_NAMES[b as usize]);
                ui.text(id, format_args!("CH{}   {}", i + 1, OrDash(name)));
            }
            ui.choose(&PADS, Some(now))
                .text(id!(pat_bit), format_args!("CH{}   {}   ›", now + 1, OrDash(bit(now).map(q::bit_label))))
                .text(id!(pat_level), OrDash(levels.map(|v| volts(v[now], 4))));
        }
        if dual {
            let (second, times) = match q {
                Values::Delay(b) if is(Family::Delay) => (Some(b), None),
                Values::SetupHold(b, s, h) => (Some(b).filter(|_| is(Family::SetupHold)), Some((s, h))),
                _ => (None, None),
            };
            let source = OrDash(second.map(|b| b.source.replace("CHAN", "CH")));
            let role = if is(Family::Delay) { "Input B" } else { "Clock" };
            if open {
                ui.text(id!(secondary_open), format_args!("‹   {role} controls"));
            } else {
                ui.text(id!(secondary_open), format_args!("{role}   {source}   ›"));
            }
            ui.text(id!(secondary_source), format_args!("{role}   {source}"))
                .text(id!(secondary_slope), format_args!("Edge   {}", OrDash(second.map(|b| b.slope))))
                .text(id!(secondary_level), OrDash(second.map(|b| volts(b.volts, 4))))
                .text(id!(setup_t), OrDash(times.map(|t| seconds(t.0, 4))))
                .text(id!(hold_t), OrDash(times.map(|t| seconds(t.1, 4))));
        }
    }
    /// Opens the second input or selects a pattern channel, or gives the change this button asks for.
    pub fn multi_trigger_click(&mut self, cx: &mut Cx, id: LiveId, f: Family, snapshot: &Snapshot) -> Option<Change> {
        if id == id!(secondary_open) {
            self.trigger_secondary_open = !self.trigger_secondary_open;
            edit(cx);
        }
        // A tenth of the input's scale, up or down.
        let step = |i: usize, up| snapshot.setup.vertical[i].map(|s| if up { s.0 / 10. } else { -s.0 / 10. });
        let time = |t: f64, up| step_125(t.max(1e-12), up);
        match (f, snapshot.setup.trigger_path.qualifier) {
            (_, Values::Pattern(g, bits, levels)) if f == g => {
                if let Some(i) = choice_of(&PADS, id) {
                    self.pattern_input = i;
                    edit(cx);
                }
                let i = self.pattern_input;
                let count = if f == Family::Duration { 3 } else { 5 };
                Some(match id {
                    id!(pat_bit) => Change::BitAt(i as u8, (bits[i].min(count - 1) + 1) % count),
                    id!(pat_less) | id!(pat_more) => Change::LevelAt(i as u8, levels[i] + step(i, id == id!(pat_more))?),
                    _ => return None,
                })
            }
            (Family::Delay, Values::Delay(b)) | (Family::SetupHold, Values::SetupHold(b, ..)) if self.trigger_secondary_open => {
                let input = q::ANALOG.iter().position(|s| *s == b.source);
                Some(match id {
                    id!(secondary_source) => Change::Source2(cycle(&q::ANALOG, b.source)),
                    id!(secondary_slope) => Change::Slope2(q::next(&q::EDGES, b.slope)),
                    id!(secondary_less) | id!(secondary_more) => Change::Level2(b.volts + step(input?, id == id!(secondary_more))?),
                    _ => return None,
                })
            }
            (Family::SetupHold, Values::SetupHold(_, s, h)) => Some(match id {
                id!(setup_less) => Change::Setup(time(s, false)),
                id!(setup_more) => Change::Setup(time(s, true)),
                id!(hold_less) => Change::Hold(time(h, false)),
                id!(hold_more) => Change::Hold(time(h, true)),
                _ => return None,
            }),
            _ => None,
        }
    }
}
