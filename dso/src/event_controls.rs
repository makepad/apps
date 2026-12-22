use super::*;
use crate::event_search::{Hit, Kind, Search, TABLE_ROWS};

fn hit_label(number: usize, hit: Hit) -> String {
    let t = seconds(hit.time, 6);
    match hit.width {
        Some(w) => format!("#{number}    {t}    ·    width {}", seconds(w, 5)),
        None => format!("#{number}    {t}"),
    }
}

pub(super) fn caption(s: &Search) -> String {
    let c = s.criteria;
    let mut criteria = format!("{} at {}", c.kind.label(), volts(c.threshold, 4));
    if c.kind.pulse() {
        criteria = format!("{} {} at {}", c.kind.label(), seconds(c.width, 4), volts(c.threshold, 4));
    }
    match s.get(s.selected) {
        Some(hit) => {
            let w = hit.width.map(|w| format!("  width {}", seconds(w, 4))).unwrap_or_default();
            format!("{}/{}   {}{w}   ·   {criteria}", s.selected + 1, s.total, seconds(hit.time, 5))
        }
        None => format!("{criteria}   ·   No matching events"),
    }
}

fn row_ids() -> [&'static [LiveId]; TABLE_ROWS] {
    [ids!(search_row_a), ids!(search_row_b), ids!(search_row_c)]
}

impl App {
    pub(super) fn sync_event_controls(&mut self, cx: &mut Cx, active: bool) {
        self.panel.widget(cx, ids!(raw_search_controls)).set_visible(cx, active);
        let raw = &cx.get_global::<Instrument>().raw;
        let record = raw.record.is_some();
        self.panel.button(cx, ids!(raw_find)).set_enabled(cx, record);
        if !active {
            return;
        }
        let instrument = cx.get_global::<Instrument>();
        let (readable, writable) = instrument.edge_copy_available();
        let saving = instrument.raw.event_io.saving();
        let s = &instrument.raw.search;
        let (c, editing, table, total, index, rows) =
            (s.criteria, s.editing, s.table, s.total, s.selected, s.rows());
        self.panel.widget(cx, ids!(search_exchange)).set_visible(cx, editing);
        self.panel.button(cx, ids!(search_get_trigger)).set_enabled(cx, readable);
        self.panel.button(cx, ids!(search_set_trigger)).set_enabled(cx, writable);
        self.panel.widget(cx, ids!(search_export)).set_visible(cx, table);
        self.panel.button(cx, ids!(search_export)).set_enabled(cx, total > 0 && !saving);
        self.panel.widget(cx, ids!(search_kind)).set_text(cx, c.kind.label());
        self.panel.widget(cx, ids!(search_criteria)).set_visible(cx, editing);
        self.panel.widget(cx, ids!(search_pulse)).set_visible(cx, editing && c.kind.pulse());
        self.panel.widget(cx, ids!(search_table)).set_visible(cx, table && total > 0);
        for id in [ids!(search_first), ids!(search_prev), ids!(search_next), ids!(search_last)] {
            self.panel.widget(cx, id).set_visible(cx, !editing);
        }
        self.panel
            .widget(cx, ids!(search_edit))
            .set_text(cx, if editing { "Show waveform" } else { "Criteria" });
        self.panel.widget(cx, ids!(search_list)).set_text(cx, if table { "Waveform" } else { "Event table" });
        self.panel.button(cx, ids!(search_list)).set_enabled(cx, total > 0 || table);
        self.panel.widget(cx, ids!(search_prev)).set_text(cx, if table { "Back 3" } else { "Previous" });
        self.panel.widget(cx, ids!(search_next)).set_text(cx, if table { "Next 3" } else { "Next" });
        let first = index / TABLE_ROWS * TABLE_ROWS;
        for (id, enabled) in [
            (ids!(search_first), index > 0),
            (ids!(search_last), index + 1 < total),
            (ids!(search_prev), if table { first > 0 } else { index > 0 }),
            (ids!(search_next), if table { first + TABLE_ROWS < total } else { index + 1 < total }),
        ] {
            self.panel.button(cx, id).set_enabled(cx, enabled);
        }
        if table {
            for (id, row) in row_ids().into_iter().zip(rows) {
                self.panel.widget(cx, id).set_visible(cx, row.is_some());
                if let Some((i, hit)) = row {
                    self.panel.widget(cx, id).set_text(cx, &hit_label(i + 1, hit));
                    highlight_button(cx, &self.panel, id, i == index);
                }
            }
        }
    }
}

pub(super) fn handle(cx: &mut Cx, panel: &WidgetRef, actions: &Actions) {
    let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
    let import = clicked(cx, ids!(search_get_trigger));
    let apply = clicked(cx, ids!(search_set_trigger));
    let export = clicked(cx, ids!(search_export));
    if import || apply || export {
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        let result = if import {
            s.import_edge()
        } else if apply {
            s.apply_edge()
        } else {
            s.save_events(&pool)
        };
        if let Err(e) = result {
            s.raw.message = Some(e);
            s.dirty = true;
        }
        return;
    }
    let edit = clicked(cx, ids!(search_edit));
    let list = clicked(cx, ids!(search_list));
    if edit || list {
        let s = cx.get_global::<Instrument>();
        s.raw.message = None;
        let q = &mut s.raw.search;
        if edit {
            q.editing = !q.editing;
            q.table = false;
        }
        if list {
            q.table = !q.table;
            q.editing = false;
        }
        s.dirty = true;
        return;
    }
    let kind = clicked(cx, ids!(search_kind));
    let lower = clicked(cx, ids!(search_lower));
    let raise = clicked(cx, ids!(search_raise));
    let shorter = clicked(cx, ids!(search_shorter));
    let longer = clicked(cx, ids!(search_longer));
    if kind || lower || raise || shorter || longer {
        let s = cx.get_global::<Instrument>();
        let Some(r) = &s.raw.record else {
            return;
        };
        let mut c = s.raw.search.criteria;
        if kind {
            let i = Kind::ALL.iter().position(|&k| k == c.kind).unwrap();
            c.kind = Kind::ALL[(i + 1) % Kind::ALL.len()];
        }
        if lower {
            c.threshold -= r.scale / 10.;
        }
        if raise {
            c.threshold += r.scale / 10.;
        }
        if shorter {
            c.width = (c.width / 2.).max(r.data.x_increment / 1024.);
        }
        if longer {
            c.width *= 2.;
        }
        s.dirty |= s.raw.configure_search(c);
        return;
    }
    let Some((i, total, table)) = cx
        .get_global_ref::<Instrument>()
        .map(|s| (s.raw.search.selected, s.raw.search.total, s.raw.search.table))
    else {
        return;
    };
    let row = if table { row_ids().into_iter().position(|id| clicked(cx, id)) } else { None };
    let page = i / TABLE_ROWS * TABLE_ROWS;
    let next = if let Some(row) = row {
        page + row
    } else if clicked(cx, ids!(search_first)) {
        0
    } else if clicked(cx, ids!(search_last)) {
        total.saturating_sub(1)
    } else if clicked(cx, ids!(search_prev)) {
        if table {
            page.saturating_sub(TABLE_ROWS)
        } else {
            i.saturating_sub(1)
        }
    } else if clicked(cx, ids!(search_next)) {
        if table {
            page + TABLE_ROWS
        } else {
            i + 1
        }
    } else {
        return;
    };
    let s = cx.get_global::<Instrument>();
    if s.raw.select_event(next) {
        if row.is_some() {
            s.raw.search.table = false;
        }
        s.dirty = true;
    }
}
