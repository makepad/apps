//! Controls for multi-input analog triggers. Editing a pattern channel selects
//! its threshold and state independently of the front-panel vertical dial focus.
use crate::{
    trigger_family::Family,
    trigger_qualifier::{self as q, Change, Values},
    *,
};
const PADS: [&[LiveId]; 4] = [ids!(pat_ch1), ids!(pat_ch2), ids!(pat_ch3), ids!(pat_ch4)];
impl App {
    pub fn show_multi_trigger(&self, cx: &mut Cx, f: Option<Family>, q: Values) {
        let visible =
            |cx: &mut Cx, id: &[LiveId], on| self.panel.widget(cx, id).set_visible(cx, on);
        let label = |cx: &mut Cx, id: &[LiveId], s: &str| self.panel.widget(cx, id).set_text(cx, s);
        let dual = matches!(f, Some(Family::Delay | Family::SetupHold));
        let pattern = matches!(f, Some(Family::Pattern | Family::Duration));
        let primary = !pattern && f != Some(Family::Bus);
        let slope = matches!(
            f,
            None | Some(
                Family::Edge | Family::Timeout | Family::Slope | Family::Delay | Family::NthEdge
            )
        );
        visible(cx, ids!(trig_source_label), primary);
        visible(cx, ids!(trig_source_choices), primary);
        visible(cx, ids!(trig_slope_label), slope);
        visible(cx, ids!(trig_slope_choices), slope);
        visible(
            cx,
            ids!(trig_base_level),
            primary && !matches!(f, Some(Family::Window | Family::Runt | Family::Slope)),
        );
        label(
            cx,
            ids!(trig_level_caption),
            match f {
                Some(Family::Delay) => "LEVEL A",
                Some(Family::SetupHold) => "DATA LEVEL",
                _ => "LEVEL",
            },
        );
        visible(cx, ids!(pattern_editor), pattern);
        visible(cx, ids!(secondary_open), dual);
        visible(
            cx,
            ids!(secondary_editor),
            dual && self.trigger_secondary_open,
        );
        visible(
            cx,
            ids!(setup_times),
            f == Some(Family::SetupHold) && !self.trigger_secondary_open,
        );
        if pattern {
            let data = match q {
                Values::Pattern(fam, b, v) if f == Some(fam) => Some((b, v)),
                _ => None,
            };
            let effective = |bit: u8| {
                if f == Some(Family::Duration) && bit >= 3 {
                    2
                } else {
                    bit
                }
            };
            for (i, id) in PADS.into_iter().enumerate() {
                let bit = data.map_or("—", |(b, _)| q::BIT_NAMES[effective(b[i]) as usize]);
                label(cx, id, &format!("CH{}   {bit}", i + 1));
                highlight_button(cx, &self.panel, id, i == self.pattern_input);
            }
            let i = self.pattern_input;
            let state = data.map_or("—", |(b, _)| q::bit_label(effective(b[i])));
            label(cx, ids!(pat_bit), &format!("CH{}   {state}   ›", i + 1));
            label(
                cx,
                ids!(pat_level),
                &data.map_or_else(|| "—".into(), |(_, v)| volts(v[i], 4)),
            );
        }
        if dual {
            let secondary = match (f, q) {
                (Some(Family::Delay), Values::Delay(b))
                | (Some(Family::SetupHold), Values::SetupHold(b, _, _)) => Some(b),
                _ => None,
            };
            let source = secondary.map_or_else(|| "—".into(), |b| b.source.replace("CHAN", "CH"));
            let role = if f == Some(Family::Delay) {
                "Input B"
            } else {
                "Clock"
            };
            label(
                cx,
                ids!(secondary_open),
                &if self.trigger_secondary_open {
                    format!("‹   {role} controls")
                } else {
                    format!("{role}   {source}   ›")
                },
            );
            label(cx, ids!(secondary_source), &format!("{role}   {source}"));
            label(
                cx,
                ids!(secondary_slope),
                &format!("Edge   {}", secondary.map_or("—", |b| b.slope)),
            );
            label(
                cx,
                ids!(secondary_level),
                &secondary.map_or_else(|| "—".into(), |b| volts(b.volts, 4)),
            );
            let times = match q {
                Values::SetupHold(_, s, h) => Some((s, h)),
                _ => None,
            };
            label(
                cx,
                ids!(setup_t),
                &times.map_or_else(|| "—".into(), |(s, _)| seconds(s, 4)),
            );
            label(
                cx,
                ids!(hold_t),
                &times.map_or_else(|| "—".into(), |(_, h)| seconds(h, 4)),
            );
        }
    }
    pub fn change_multi_trigger(
        &mut self,
        cx: &mut Cx,
        actions: &Actions,
        f: Option<Family>,
        snapshot: &Snapshot,
    ) -> Option<Change> {
        let panel = self.panel.clone();
        let click = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if click(cx, ids!(secondary_open)) {
            self.trigger_secondary_open = !self.trigger_secondary_open;
            cx.get_global::<Instrument>().dirty = true;
        }
        let change = |cx: &mut Cx, minus: &[LiveId], plus: &[LiveId]| {
            if click(cx, minus) {
                Some(false)
            } else if click(cx, plus) {
                Some(true)
            } else {
                None
            }
        };
        let step = |i: usize| snapshot.setup.vertical[i].map(|s| s.0 / 10.);
        match (f, snapshot.setup.trigger_path.qualifier) {
            (Some(fam), Values::Pattern(g, bits, levels)) if fam == g => {
                if let Some(i) = PADS.iter().position(|id| click(cx, id)) {
                    self.pattern_input = i;
                    cx.get_global::<Instrument>().dirty = true;
                }
                let i = self.pattern_input;
                if click(cx, ids!(pat_bit)) {
                    let count = if fam == Family::Duration { 3 } else { 5 };
                    return Some(Change::BitAt(i as u8, (bits[i].min(count - 1) + 1) % count));
                }
                if let Some(up) = change(cx, ids!(pat_less), ids!(pat_more)) {
                    return Some(Change::LevelAt(
                        i as u8,
                        levels[i] + step(i)? * if up { 1. } else { -1. },
                    ));
                }
            }
            (Some(Family::Delay), Values::Delay(b))
            | (Some(Family::SetupHold), Values::SetupHold(b, _, _)) => {
                if self.trigger_secondary_open {
                    if click(cx, ids!(secondary_source)) {
                        let source = q::ANALOG
                            .iter()
                            .position(|s| *s == b.source)
                            .map_or(q::ANALOG[0], |i| q::ANALOG[(i + 1) % 4]);
                        return Some(Change::Source2(source));
                    }
                    if click(cx, ids!(secondary_slope)) {
                        return Some(Change::Slope2(q::next(&q::EDGES, b.slope)));
                    }
                    if let Some(up) = change(cx, ids!(secondary_less), ids!(secondary_more)) {
                        let ch = q::ANALOG.iter().position(|c| *c == b.source)?;
                        return Some(Change::Level2(
                            b.volts + step(ch)? * if up { 1. } else { -1. },
                        ));
                    }
                } else if let Values::SetupHold(_, s, h) = snapshot.setup.trigger_path.qualifier {
                    if let Some(up) = change(cx, ids!(setup_less), ids!(setup_more)) {
                        return Some(Change::Setup(step_125(s.max(1e-12), up)));
                    }
                    if let Some(up) = change(cx, ids!(hold_less), ids!(hold_more)) {
                        return Some(Change::Hold(step_125(h.max(1e-12), up)));
                    }
                }
            }
            _ => {}
        }
        None
    }
}
