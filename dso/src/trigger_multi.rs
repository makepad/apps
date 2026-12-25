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
        let caption = match f {
            Some(Family::Delay) => "Level A",
            Some(Family::SetupHold) => "Data level",
            _ => "Level",
        };
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(trig_source_choices), primary)
            .show(id!(trig_slope_choices), slope)
            .show(id!(trig_base_level), primary && !matches!(f, Some(Family::Window | Family::Runt | Family::Slope)))
            .text(id!(trig_level_caption), caption)
            .show(id!(pattern_editor), pattern)
            .show(id!(secondary_editor), dual)
            .show(id!(setup_times), is(Family::SetupHold));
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
            ui.text(id!(secondary_source), format_args!("{role}   {source}"))
                .text(id!(secondary_slope), format_args!("Edge   {}", OrDash(second.map(|b| b.slope))))
                .text(id!(secondary_level), OrDash(second.map(|b| volts(b.volts, 4))))
                .text(id!(setup_t), OrDash(times.map(|t| seconds(t.0, 4))))
                .text(id!(hold_t), OrDash(times.map(|t| seconds(t.1, 4))));
        }
    }
    /// Selects a pattern channel, or gives the change this button asks for.
    pub fn multi_trigger_click(&mut self, cx: &mut Cx, id: LiveId, f: Family, snapshot: &Snapshot) -> Option<Change> {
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
            (Family::Delay, Values::Delay(b)) | (Family::SetupHold, Values::SetupHold(b, ..)) => {
                let input = q::ANALOG.iter().position(|s| *s == b.source);
                let times = if let Values::SetupHold(_, s, h) = snapshot.setup.trigger_path.qualifier { Some((s, h)) } else { None };
                Some(match id {
                    id!(secondary_source) => Change::Source2(cycle(&q::ANALOG, b.source)),
                    id!(secondary_slope) => Change::Slope2(q::next(&q::EDGES, b.slope)),
                    id!(secondary_less) | id!(secondary_more) => Change::Level2(b.volts + step(input?, id == id!(secondary_more))?),
                    id!(setup_less) | id!(setup_more) => Change::Setup(time(times?.0, id == id!(setup_more))),
                    id!(hold_less) | id!(hold_more) => Change::Hold(time(times?.1, id == id!(hold_more))),
                    _ => return None,
                })
            }
            _ => None,
        }
    }
}
