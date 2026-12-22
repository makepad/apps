use super::{panel_state::Text, *};
use crate::event_search::{Hit, Kind, Search, TABLE_ROWS};
use makepad_widgets::makepad_script::*;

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

type HitLine = Text<(usize, Hit)>;

/// `mod.dso.state.search`: the events found in the frozen record.
#[derive(ScriptState)]
pub struct SearchState {
    kind: &'static str,
    pulse: bool,
    editing: bool,
    table: bool,
    total: usize,
    /// Which row of the table is selected, from 1.
    picked: usize,
    row1: Option<HitLine>,
    row2: Option<HitLine>,
    row3: Option<HitLine>,
    /// Events before and after the selected one, and before and after the event or rows shown.
    earlier: bool,
    later: bool,
    before: bool,
    after: bool,
    readable: bool,
    writable: bool,
    saving: bool,
}

/// `mod.dso.send.search`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum SearchCmd {
    #[pick] Kind,
    #[live(false)] Level(bool),
    #[live(false)] Width(bool),
    Edit,
    Table,
    #[live(1)] Row(u32),
    #[live(false)] Step(bool),
    // The first or the last event.
    #[live(false)] End(bool),
    ReadTrigger,
    ApplyTrigger,
    Export,
}

/// The event `cmd` selects among `total`.
fn selection(cmd: &SearchCmd, selected: usize, total: usize, table: bool) -> Option<usize> {
    let page = selected / TABLE_ROWS * TABLE_ROWS;
    Some(match *cmd {
        SearchCmd::Row(row) if table => page + (row as usize).checked_sub(1)?,
        SearchCmd::End(last) => if last { total.saturating_sub(1) } else { 0 },
        SearchCmd::Step(next) => match (table, next) {
            (true, true) => page + TABLE_ROWS,
            (true, false) => page.saturating_sub(TABLE_ROWS),
            (false, true) => selected + 1,
            (false, false) => selected.saturating_sub(1),
        },
        _ => return None,
    })
}

impl App {
    pub(super) fn search_state(&self, s: &Instrument) -> SearchState {
        let (readable, writable) = s.edge_copy_available();
        let q = &s.raw.search;
        let rows = q.rows();
        let row = |i: usize| rows[i].filter(|_| q.table).map(|(index, hit)| Text((index + 1, hit), |(number, hit)| hit_label(number, hit)));
        let shown = if q.table { TABLE_ROWS } else { 1 };
        let first = q.selected / shown * shown;
        SearchState {
            kind: q.criteria.kind.label(),
            pulse: q.criteria.kind.pulse(),
            editing: q.editing,
            table: q.table,
            total: q.total,
            picked: q.selected % TABLE_ROWS + 1,
            row1: row(0), row2: row(1), row3: row(2),
            earlier: q.selected > 0,
            later: q.selected + 1 < q.total,
            before: first > 0,
            after: first + shown < q.total,
            readable, writable,
            saving: s.raw.event_io.saving(),
        }
    }

    pub(super) fn search_command(&mut self, cx: &mut Cx, cmd: &SearchCmd) {
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        if !s.focus || s.raw.source.is_none() || s.raw.tool != crate::raw_record::Tool::Search { return; }
        s.dirty = true;
        let q = &mut s.raw.search;
        let result = match *cmd {
            SearchCmd::ReadTrigger => s.import_edge(),
            SearchCmd::ApplyTrigger => s.apply_edge(),
            SearchCmd::Export => s.save_events(&pool),
            SearchCmd::Edit => { (q.editing, q.table, s.raw.message) = (!q.editing, false, None); Ok(()) }
            SearchCmd::Table => { (q.table, q.editing, s.raw.message) = (!q.table, false, None); Ok(()) }
            SearchCmd::Kind | SearchCmd::Level(_) | SearchCmd::Width(_) => {
                let Some(r) = &s.raw.record else { return };
                let mut c = q.criteria;
                match *cmd {
                    SearchCmd::Level(up) => c.threshold += if up { 0.1 } else { -0.1 } * r.scale,
                    SearchCmd::Width(longer) => c.width = if longer { c.width * 2. } else { (c.width / 2.).max(r.data.x_increment / 1024.) },
                    _ => c.kind = Kind::ALL[(c.kind as usize + 1) % Kind::ALL.len()],
                }
                s.raw.configure_search(c);
                Ok(())
            }
            SearchCmd::Row(_) | SearchCmd::Step(_) | SearchCmd::End(_) => {
                let next = selection(cmd, q.selected, q.total, q.table);
                if next.is_some_and(|next| s.raw.select_event(next)) && matches!(cmd, SearchCmd::Row(_)) { s.raw.search.table = false; }
                Ok(())
            }
        };
        if let Err(error) = result { s.raw.message = Some(error); }
    }
}

#[test]
fn a_table_steps_by_its_rows_and_a_waveform_by_one_event() {
    use SearchCmd as C;
    for (cmd, table, expected) in [(C::Step(true), false, Some(5)), (C::Step(false), false, Some(3)), (C::Step(true), true, Some(6)), (C::Step(false), true, Some(0)),
        (C::Row(3), true, Some(5)), (C::Row(1), false, None), (C::Row(0), true, None), (C::End(true), false, Some(9)), (C::End(false), true, Some(0)), (C::Edit, true, None)] {
        assert_eq!(selection(&cmd, 4, 10, table), expected, "{cmd:?} table={table}");
    }
    assert_eq!(selection(&C::End(true), 0, 0, false), Some(0));
}
