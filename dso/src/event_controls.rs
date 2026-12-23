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

const ROWS: [LiveId; TABLE_ROWS] = [id!(search_row_a), id!(search_row_b), id!(search_row_c)];

impl App {
    pub(super) fn sync_event_controls(&mut self, cx: &mut Cx, active: bool) {
        let instrument = inst(cx);
        let record = instrument.raw.record.is_some();
        let (readable, writable) = instrument.edge_copy_available();
        let saving = instrument.raw.event_io.saving();
        let s = &instrument.raw.search;
        let (c, editing, table, total, index, rows) =
            (s.criteria, s.editing, s.table, s.total, s.selected, s.rows());
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(raw_search_controls), active).enable(id!(raw_find), record);
        if !active {
            return;
        }
        let first = index / TABLE_ROWS * TABLE_ROWS;
        let (back, forward) = if table { (first > 0, first + TABLE_ROWS < total) } else { (index > 0, index + 1 < total) };
        for id in [id!(search_first), id!(search_prev), id!(search_next), id!(search_last)] {
            ui.show(id, !editing);
        }
        ui.show(id!(search_exchange), editing)
            .enable(id!(search_get_trigger), readable)
            .enable(id!(search_set_trigger), writable)
            .show(id!(search_export), table)
            .enable(id!(search_export), total > 0 && !saving)
            .text(id!(search_kind), c.kind.label())
            .show(id!(search_criteria), editing)
            .show(id!(search_pulse), editing && c.kind.pulse())
            .show(id!(search_table), table && total > 0)
            .text(id!(search_edit), if editing { "Show waveform" } else { "Criteria" })
            .text(id!(search_list), if table { "Waveform" } else { "Event table" })
            .enable(id!(search_list), total > 0 || table)
            .text(id!(search_prev), if table { "Back 3" } else { "Previous" })
            .text(id!(search_next), if table { "Next 3" } else { "Next" })
            .enable(id!(search_first), index > 0)
            .enable(id!(search_last), index + 1 < total)
            .enable(id!(search_prev), back)
            .enable(id!(search_next), forward);
        if table {
            for (id, row) in ROWS.into_iter().zip(rows) {
                ui.text_or_hide(id, row.map(|(i, hit)| hit_label(i + 1, hit))).active(id, row.is_some_and(|(i, _)| i == index));
            }
        }
    }
}

pub(super) fn handle(cx: &mut Cx, panel: &WidgetRef, actions: &Actions) {
    for id in panel.clicks(cx, actions) {
        let pool = cx.task_pool();
        let s = inst(cx);
        let q = &mut s.raw.search;
        let (i, page, table, mut c) = (q.selected, q.selected / TABLE_ROWS * TABLE_ROWS, q.table, q.criteria);
        let exchanged = match id {
            id!(search_get_trigger) => s.import_edge(),
            id!(search_set_trigger) => s.apply_edge(),
            id!(search_export) => s.save_events(&pool),
            id!(search_edit) | id!(search_list) => {
                (q.editing, q.table) = if id == id!(search_edit) { (!q.editing, false) } else { (false, !table) };
                s.raw.message = None;
                s.dirty = true;
                continue;
            }
            id!(search_kind) | id!(search_lower) | id!(search_raise) | id!(search_shorter) | id!(search_longer) => {
                let Some(r) = &s.raw.record else { continue };
                match id {
                    id!(search_kind) => c.kind = cycle(&Kind::ALL, c.kind),
                    id!(search_lower) => c.threshold -= r.scale / 10.,
                    id!(search_raise) => c.threshold += r.scale / 10.,
                    id!(search_shorter) => c.width = (c.width / 2.).max(r.data.x_increment / 1024.),
                    _ => c.width *= 2.,
                }
                s.dirty |= s.raw.configure_search(c);
                continue;
            }
            _ => {
                let row = ROWS.iter().position(|row| *row == id).filter(|_| table);
                let next = match id {
                    id!(search_first) => 0,
                    id!(search_last) => q.total.saturating_sub(1),
                    id!(search_prev) => if table { page.saturating_sub(TABLE_ROWS) } else { i.saturating_sub(1) },
                    id!(search_next) => if table { page + TABLE_ROWS } else { i + 1 },
                    _ => if let Some(row) = row { page + row } else { continue },
                };
                if s.raw.select_event(next) {
                    s.raw.search.table &= row.is_none();
                    s.dirty = true;
                }
                continue;
            }
        };
        if let Err(e) = exchanged {
            s.raw.message = Some(e);
            s.dirty = true;
        }
    }
}
