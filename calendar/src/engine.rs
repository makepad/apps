//! Recurrence expansion, overlap lanes, timeline geometry, drafts, search.

use crate::model::*;
use makepad_civil_time::{self as civil, Day};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OccurrenceList {
    pub items: Vec<Occurrence>,
    pub truncated: bool,
}

impl OccurrenceList {
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            truncated: false,
        }
    }
}

fn duration_days_span(timing: Timing) -> i32 {
    match timing {
        Timing::AllDay {
            start,
            end_exclusive,
        } => end_exclusive - start,
        Timing::Timed { start, end } => {
            let last = if end.minute == 0 {
                end.day
            } else {
                end.day + 1
            };
            (last - start.day).max(1)
        }
    }
}

fn occurrence_at(event: &CalendarEvent, start_day: Day) -> Option<Occurrence> {
    let timing = match event.timing {
        Timing::Timed { start, end } => {
            let dur = end.abs_minutes() - start.abs_minutes();
            let s = LocalMinute {
                day: start_day,
                minute: start.minute,
            };
            let e = s.add_minutes(dur as i32)?;
            Timing::Timed { start: s, end: e }
        }
        Timing::AllDay {
            start,
            end_exclusive,
        } => {
            let dur = end_exclusive - start;
            Timing::AllDay {
                start: start_day,
                end_exclusive: start_day + dur,
            }
        }
    };
    Some(Occurrence {
        key: OccurrenceKey {
            event_id: event.id,
            start_day,
        },
        timing,
    })
}

fn monthly_start(anchor: Day, n: i32) -> Day {
    civil::add_months(anchor, n)
}

fn first_n_for_step(anchor: Day, step_days: i32, range_start: Day, span_days: i32) -> i32 {
    // First n ≥ 0 whose occurrence `[start, start+span)` intersects `[range_start, …)`.
    // Intersects when start < range_end (handled by caller) and start + span > range_start
    // i.e. start > range_start - span.
    let earliest = range_start - (span_days - 1).max(0);
    if earliest <= anchor {
        0
    } else {
        let delta = earliest - anchor;
        (delta + step_days - 1) / step_days
    }
}

fn first_n_monthly(anchor: Day, range_start: Day, span_days: i32) -> i32 {
    let earliest = range_start - (span_days - 1).max(0);
    if earliest <= anchor {
        return 0;
    }
    let (ay, am, _) = civil::to_ymd(anchor);
    let (ey, em, _) = civil::to_ymd(earliest);
    let n = (ey * 12 + em as i32) - (ay * 12 + am as i32);
    (n - 1).max(0)
}

/// Expand masters that intersect `[range_start, range_end)` (half-open days).
/// Range length must be ≤ 366 days. `limit` caps the result; `truncated` is
/// set when more would have been returned. Seeking a decades-old series is
/// O(range), not O(age).
pub fn expand_range(
    events: &[CalendarEvent],
    range_start: Day,
    range_end: Day,
    limit: usize,
) -> Result<OccurrenceList, String> {
    expand_filtered(events, range_start, range_end, limit, |_| true, |_| true)
}

#[cfg(test)]
thread_local! {
    pub static EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Keep the earliest qualifying occurrences, regardless of master order.
fn expand_filtered(
    events: &[CalendarEvent],
    range_start: Day,
    range_end: Day,
    limit: usize,
    include_event: impl Fn(&CalendarEvent) -> bool,
    include_occurrence: impl Fn(&Occurrence) -> bool,
) -> Result<OccurrenceList, String> {
    #[cfg(test)]
    EXPANSIONS.with(|count| count.set(count.get() + 1));
    if range_end < range_start {
        return Err("range is inverted".into());
    }
    if range_end - range_start > MAX_QUERY_DAYS {
        return Err("range exceeds 366 days".into());
    }
    if range_start == range_end {
        return Ok(OccurrenceList::empty());
    }
    let cap = limit;
    let mut retained = std::collections::BTreeMap::new();
    let mut truncated = false;
    let mut series = Vec::new();
    for event in events.iter().filter(|e| include_event(e)) {
        series.clear();
        truncated |= expand_event(event, range_start, range_end, usize::MAX, &mut series);
        let title: std::rc::Rc<str> = event.title.to_lowercase().into();
        for occurrence in series.iter().filter(|o| include_occurrence(o)) {
            retained.insert(occurrence_sort_key(occurrence, title.clone()), *occurrence);
            if retained.len() > cap {
                retained.pop_last();
                truncated = true;
            }
        }
    }
    Ok(OccurrenceList { items: retained.into_values().collect(), truncated })
}

fn expand_event(
    event: &CalendarEvent,
    range_start: Day,
    range_end: Day,
    cap: usize,
    out: &mut Vec<Occurrence>,
) -> bool {
    let span = duration_days_span(event.timing).max(1);
    let anchor = event.timing.start_day();
    match event.repeat {
        Repeat::None => {
            if let Some(occ) = occurrence_at(event, anchor) {
                if occ.timing.intersects_range(range_start, range_end) {
                    if out.len() >= cap {
                        return true;
                    }
                    out.push(occ);
                }
            }
            false
        }
        Repeat::Daily => expand_step(event, range_start, range_end, cap, out, 1, span),
        Repeat::Weekly => expand_step(event, range_start, range_end, cap, out, 7, span),
        Repeat::Monthly => expand_monthly(event, range_start, range_end, cap, out, span, false),
        Repeat::Yearly => expand_monthly(event, range_start, range_end, cap, out, span, true),
    }
}

fn expand_step(
    event: &CalendarEvent,
    range_start: Day,
    range_end: Day,
    cap: usize,
    out: &mut Vec<Occurrence>,
    step: i32,
    span: i32,
) -> bool {
    let anchor = event.timing.start_day();
    let mut n = first_n_for_step(anchor, step, range_start, span);
    for _ in 0..(MAX_QUERY_DAYS + span + 2) {
        let start = civil::add_days(anchor, n * step);
        if start >= range_end {
            break;
        }
        if let Some(occ) = occurrence_at(event, start) {
            if occ.timing.intersects_range(range_start, range_end) {
                if out.len() >= cap {
                    return true;
                }
                out.push(occ);
            }
        }
        n += 1;
    }
    false
}

fn expand_monthly(
    event: &CalendarEvent,
    range_start: Day,
    range_end: Day,
    cap: usize,
    out: &mut Vec<Occurrence>,
    span: i32,
    yearly: bool,
) -> bool {
    let anchor = event.timing.start_day();
    let mut n = first_n_monthly(anchor, range_start, span);
    let step = if yearly { 12 } else { 1 };
    n -= n % step;
    loop {
        let start = monthly_start(anchor, n);
        if start >= range_end {
            break;
        }
        if let Some(occ) = occurrence_at(event, start) {
            if occ.timing.intersects_range(range_start, range_end) {
                if out.len() >= cap {
                    return true;
                }
                out.push(occ);
            }
        }
        let Some(next) = n.checked_add(step) else { return true };
        n = next;
    }
    false
}

pub fn sort_occurrences(doc: &CalendarDocument, list: &mut OccurrenceList) {
    let titles: std::collections::BTreeMap<_, _> = doc.events.iter()
        .map(|e| (e.id, std::rc::Rc::<str>::from(e.title.to_lowercase()))).collect();
    list.items.sort_by_cached_key(|occ| {
        let title = titles.get(&occ.key.event_id).cloned().unwrap_or_default();
        occurrence_sort_key(occ, title)
    });
}

pub fn occurrences_for_day(
    doc: &CalendarDocument,
    day: Day,
    visible_only: bool,
    limit: usize,
) -> OccurrenceList {
    occurrences_in_range(doc, day, day + 1, visible_only, limit)
}

pub fn occurrences_in_range(
    doc: &CalendarDocument,
    start: Day,
    end: Day,
    visible_only: bool,
    limit: usize,
) -> OccurrenceList {
    qualifying_occurrences(doc, start, end, visible_only, limit, |_| true)
}

pub fn qualifying_occurrences(
    doc: &CalendarDocument,
    start: Day,
    end: Day,
    visible_only: bool,
    limit: usize,
    include: impl Fn(&Occurrence) -> bool,
) -> OccurrenceList {
    expand_filtered(&doc.events, start, end, limit, |e| {
        !visible_only || calendar_by_id(doc, e.calendar_id).is_some_and(|c| c.visible)
    }, include).unwrap_or_else(|_| OccurrenceList::empty())
}

/// Search title, notes, and calendar name case-insensitively over
/// `[today−90, today+276)`. Hidden calendars are omitted from UI results.
pub fn search(
    doc: &CalendarDocument,
    query: &str,
    today: Day,
    visible_only: bool,
) -> OccurrenceList {
    let q = query.trim();
    if q.is_empty() {
        return OccurrenceList::empty();
    }
    let needle = q.to_lowercase();
    let start = today - SEARCH_BACK_DAYS;
    let end = today + SEARCH_FORWARD_DAYS;
    expand_filtered(&doc.events, start, end, SEARCH_LIMIT, |event| {
        let cal = calendar_by_id(doc, event.calendar_id);
        if visible_only && !cal.is_some_and(|c| c.visible) {
            return false;
        }
        event.title.to_lowercase().contains(&needle)
            || event.notes.to_lowercase().contains(&needle)
            || cal.is_some_and(|c| c.name.to_lowercase().contains(&needle))
    }, |_| true).unwrap_or_else(|_| OccurrenceList::empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneAssignment {
    pub index: usize,
    pub lane: usize,
    pub lanes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneInterval {
    pub index: usize,
    pub start: i64,
    pub end: i64,
    pub event_id: EventId,
}

/// Partition connected overlap groups, then greedy-assign the lowest free
/// lane. Intervals that only touch at an endpoint may share a lane.
pub fn assign_lanes(mut intervals: Vec<LaneInterval>) -> Vec<LaneAssignment> {
    if intervals.is_empty() {
        return Vec::new();
    }
    intervals.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then(b.end.cmp(&a.end))
            .then(a.event_id.cmp(&b.event_id))
            .then(a.index.cmp(&b.index))
    });
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    let mut active = BinaryHeap::<Reverse<(i64, usize)>>::new();
    let mut free = BinaryHeap::<Reverse<usize>>::new();
    let mut out: Vec<LaneAssignment> = Vec::with_capacity(intervals.len());
    let mut group = 0;
    let mut lanes = 0;
    for interval in intervals {
        while let Some(&Reverse((end, lane))) = active.peek() {
            if end > interval.start {
                break;
            }
            active.pop();
            free.push(Reverse(lane));
        }
        if active.is_empty() {
            for member in &mut out[group..] {
                member.lanes = lanes;
            }
            group = out.len();
            free.clear();
            lanes = 0;
        }
        let lane = if let Some(Reverse(lane)) = free.pop() {
            lane
        } else {
            lanes += 1;
            lanes - 1
        };
        active.push(Reverse((interval.end, lane)));
        out.push(LaneAssignment { index: interval.index, lane, lanes });
    }
    for member in &mut out[group..] {
        member.lanes = lanes;
    }
    out.sort_by_key(|a| a.index);
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedRect {
    pub event_index: usize,
    pub column_left: f64,
    pub column_right: f64,
    pub key: OccurrenceKey,
    pub day_index: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub lane: usize,
    pub lanes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AllDayRect {
    pub event_index: usize,
    pub key: OccurrenceKey,
    pub day_index: usize,
    pub day_span: usize,
    pub lane: usize,
    pub lanes: usize,
}

pub const HOUR_HEIGHT: f64 = 64.0;
pub const MIN_BLOCK_HEIGHT: f64 = 18.0;
pub const LANE_GAP: f64 = 3.0;
pub const EVENT_INSET: f64 = 4.0;
pub const TIMELINE_HOURS: f64 = 24.0;
pub const TIMELINE_CONTENT_HEIGHT: f64 = HOUR_HEIGHT * TIMELINE_HOURS;

fn clip_timed_to_day(timing: Timing, day: Day) -> Option<(u16, u16)> {
    match timing {
        Timing::AllDay { .. } => None,
        Timing::Timed { start, end } => {
            let ds = day as i64 * MINUTES_PER_DAY as i64;
            let de = ds + MINUTES_PER_DAY as i64;
            let a = start.abs_minutes().max(ds);
            let b = end.abs_minutes().min(de);
            if b <= a {
                return None;
            }
            Some(((a - ds) as u16, (b - ds) as u16))
        }
    }
}

pub fn timed_rects_for_days(
    occs: &[Occurrence],
    days: &[Day],
    content_width: f64,
    gutter: f64,
) -> Vec<TimedRect> {
    let n = days.len().max(1);
    let col_w = ((content_width - gutter) / n as f64).max(1.0);
    let mut rects = Vec::new();
    for (day_index, day) in days.iter().copied().enumerate() {
        let mut intervals = Vec::new();
        let mut keys = Vec::new();
        for (event_index, occ) in occs.iter().enumerate() {
            if let Some((s, e)) = clip_timed_to_day(occ.timing, day) {
                intervals.push(LaneInterval {
                    index: keys.len(),
                    start: s as i64,
                    end: e as i64,
                    event_id: occ.key.event_id,
                });
                keys.push((event_index, occ.key, s, e));
            }
        }
        let lanes = assign_lanes(intervals);
        for asg in lanes {
            let (event_index, key, s, e) = keys[asg.index];
            let column_left = gutter + col_w * day_index as f64;
            let inset = EVENT_INSET.min(col_w * 0.1);
            let stride = (col_w - inset * 2.0) / asg.lanes as f64;
            let gap = LANE_GAP.min(stride * 0.15);
            let x = column_left + inset + stride * asg.lane as f64;
            let y = s as f64 / 60.0 * HOUR_HEIGHT;
            let h = e as f64 / 60.0 * HOUR_HEIGHT - y;
            rects.push(TimedRect {
                event_index,
                column_left,
                column_right: column_left + col_w,
                key,
                day_index,
                x,
                y,
                w: stride - gap,
                h,
                lane: asg.lane,
                lanes: asg.lanes,
            });
        }
    }
    rects
}

pub fn all_day_lanes_for_days(occs: &[Occurrence], days: &[Day]) -> Vec<AllDayRect> {
    if days.is_empty() {
        return Vec::new();
    }
    let first = days[0];
    let last = *days.last().unwrap();
    let mut intervals = Vec::new();
    let mut meta = Vec::new();
    for (event_index, occ) in occs.iter().enumerate() {
        let Timing::AllDay {
            start,
            end_exclusive,
        } = occ.timing
        else {
            continue;
        };
        let s = start.max(first);
        let e = end_exclusive.min(last + 1);
        if e <= s {
            continue;
        }
        let day_index = (s - first) as usize;
        let span = (e - s) as usize;
        intervals.push(LaneInterval {
            index: meta.len(),
            start: s as i64,
            end: e as i64,
            event_id: occ.key.event_id,
        });
        meta.push((event_index, occ.key, day_index, span));
    }
    let lanes = assign_lanes(intervals);
    lanes
        .into_iter()
        .map(|asg| {
            let (event_index, key, day_index, day_span) = meta[asg.index];
            AllDayRect {
                event_index,
                key,
                day_index,
                day_span,
                lane: asg.lane,
                lanes: asg.lanes,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HitResult {
    Event(OccurrenceKey),
    Ambiguous(Day),
    Empty,
}

/// Same geometry as drawing. Crowded short blocks whose 44-point hit
/// regions overlap resolve as an agenda of the intersecting events.
pub fn hit_timed(rects: &[TimedRect], days: &[Day], x: f64, y: f64, min_hit: f64) -> HitResult {
    if !(0.0..TIMELINE_CONTENT_HEIGHT).contains(&y) {
        return HitResult::Empty;
    }
    let mut hit = HitResult::Empty;
    for r in rects {
        if x < r.column_left || x >= r.column_right {
            continue;
        }
        if x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h {
            return HitResult::Event(r.key);
        }
        let dx = (min_hit - r.w).max(0.0) * 0.5;
        let dy = (min_hit - r.h).max(0.0) * 0.5;
        if x >= r.x - dx && x < r.x + r.w + dx && y >= r.y - dy && y < r.y + r.h + dy {
            hit = match hit {
                HitResult::Empty => HitResult::Event(r.key),
                _ => HitResult::Ambiguous(days[r.day_index]),
            };
        }
    }
    hit
}

pub fn initial_scroll_for_day(clock: ClockSnapshot, day: Day, viewport_h: f64) -> f64 {
    let minute = if day == clock.today {
        clock.minute
    } else {
        8 * 60
    };
    let y = minute as f64 / 60.0 * HOUR_HEIGHT;
    let target = if day == clock.today {
        (y - viewport_h / 3.0).max(0.0)
    } else {
        y
    };
    target.min((TIMELINE_CONTENT_HEIGHT - viewport_h).max(0.0))
}

#[derive(Clone, Debug)]
pub struct DraftFields {
    pub title: String,
    pub calendar_id: Option<CalendarId>,
    pub(crate) timed_end: Option<(String, String, String)>,
    pub all_day: bool,
    pub start_date: String,
    pub start_time: String,
    pub end_date: String,
    pub end_time: String,
    pub repeat_index: usize,
    pub notes: String,
}

impl DraftFields {
    pub fn set_all_day(&mut self, all_day: bool) {
        if all_day && !self.all_day {
            if let (Some(start), Some(end)) = (
                LocalMinute::parse_iso(&format!("{}T{}", self.start_date, self.start_time)),
                LocalMinute::parse_iso(&format!("{}T{}", self.end_date, self.end_time)),
            ) {
                let timing = Timing::Timed { start, end };
                if validate_timing(timing).is_ok() {
                    if let Some(Timing::AllDay { end_exclusive, .. }) = timing.to_all_day() {
                        let inclusive = civil::format_iso(end_exclusive - 1);
                        self.timed_end = Some((self.start_date.clone(), inclusive.clone(), self.end_date.clone()));
                        self.end_date = inclusive;
                    }
                }
            }
        }
        if !all_day && self.all_day {
            if let Some((start, inclusive, original)) = self.timed_end.take() {
                if self.start_date == start && self.end_date == inclusive {
                    self.end_date = original;
                }
            }
        }
        self.all_day = all_day;
    }
    pub fn from_event(event: &CalendarEvent) -> Self {
        let (all_day, start_date, start_time, end_date, end_time) = match event.timing {
            Timing::Timed { start, end } => (
                false,
                civil::format_iso(start.day),
                start.format_hm(),
                civil::format_iso(end.day),
                end.format_hm(),
            ),
            Timing::AllDay {
                start,
                end_exclusive,
            } => (
                true,
                civil::format_iso(start),
                "09:00".into(),
                civil::format_iso(end_exclusive - 1),
                "10:00".into(),
            ),
        };
        Self {
            title: event.title.clone(),
            calendar_id: Some(event.calendar_id),
            timed_end: None,
            all_day,
            start_date,
            start_time,
            end_date,
            end_time,
            repeat_index: match event.repeat {
                Repeat::None => 0,
                Repeat::Daily => 1,
                Repeat::Weekly => 2,
                Repeat::Monthly => 3,
                Repeat::Yearly => 4,
            },
            notes: event.notes.clone(),
        }
    }
}

pub fn default_new_event(
    clock: ClockSnapshot,
    selected: Day,
    default_cal: CalendarId,
    timeline_minute: Option<u16>,
) -> CalendarEvent {
    let start = if let Some(m) = timeline_minute {
        LocalMinute {
            day: selected,
            minute: snap_minute_15(m),
        }
    } else if selected == clock.today {
        clock.next_half_hour()
    } else {
        LocalMinute {
            day: selected,
            minute: 9 * 60,
        }
    };
    let end = start.add_minutes(60).unwrap_or(start);
    CalendarEvent {
        id: EventId(0),
        calendar_id: default_cal,
        title: String::new(),
        timing: Timing::Timed { start, end },
        repeat: Repeat::None,
        notes: String::new(),
    }
}

pub fn apply_draft_fields(
    draft: &mut EventDraft,
    fields: &DraftFields,
    calendars: &[Calendar],
) -> DraftErrors {
    let mut errors = DraftErrors::default();
    match validate_title(&fields.title) {
        Ok(t) => draft.value.title = t,
        Err(e) => {
            errors.title = Some(e);
            draft.value.title = fields.title.clone();
        }
    }
    match validate_notes(&fields.notes) {
        Ok(n) => draft.value.notes = n,
        Err(e) => {
            errors.notes = Some(e);
            draft.value.notes = fields.notes.clone();
        }
    }
    let cal = fields.calendar_id.filter(|id| calendars.iter().any(|c| c.id == *id));
    match cal {
        Some(id) => draft.value.calendar_id = id,
        None => errors.calendar = Some("Unknown calendar".into()),
    }
    draft.value.repeat = match fields.repeat_index {
        1 => Repeat::Daily,
        2 => Repeat::Weekly,
        3 => Repeat::Monthly,
        4 => Repeat::Yearly,
        _ => Repeat::None,
    };

    let start_day = match civil::parse_iso(&fields.start_date) {
        Some(d) => d,
        None => {
            errors.start = Some("Start date is invalid".into());
            draft.value.timing.start_day()
        }
    };
    let end_day_raw = match civil::parse_iso(&fields.end_date) {
        Some(d) => d,
        None => {
            errors.end = Some("End date is invalid".into());
            start_day
        }
    };

    if fields.all_day {
        let end_exclusive = end_day_raw + 1;
        let timing = Timing::AllDay {
            start: start_day,
            end_exclusive,
        };
        if let Err(e) = validate_timing(timing) {
            errors.end = Some(e);
        }
        draft.value.timing = timing;
    } else {
        let start_hm = match parse_hm(&fields.start_time) {
            Some(hm) => hm,
            None => {
                errors.start = Some(
                    errors
                        .start
                        .unwrap_or_else(|| "Start time is invalid".into()),
                );
                (9, 0)
            }
        };
        let end_hm = match parse_hm(&fields.end_time) {
            Some(hm) => hm,
            None => {
                errors.end = Some(errors.end.unwrap_or_else(|| "End time is invalid".into()));
                (10, 0)
            }
        };
        let start =
            LocalMinute::from_hm(start_day, start_hm.0, start_hm.1).unwrap_or(LocalMinute {
                day: start_day,
                minute: 9 * 60,
            });
        let mut end =
            LocalMinute::from_hm(end_day_raw, end_hm.0, end_hm.1).unwrap_or(LocalMinute {
                day: end_day_raw,
                minute: 10 * 60,
            });
        if !draft.end_was_edited {
            if let Some(orig) = draft.original.as_ref() {
                if let Some(dur) = orig.timing.duration_minutes() {
                    if let Some(kept) = start.add_minutes(dur) {
                        end = kept;
                    }
                }
            } else if let Some(kept) = start.add_minutes(60) {
                end = kept;
            }
        }
        let timing = Timing::Timed { start, end };
        if let Err(e) = validate_timing(timing) {
            errors.end = Some(e);
        }
        draft.value.timing = timing;
    }
    errors
}

pub fn draft_is_dirty(draft: &EventDraft) -> bool {
    match &draft.original {
        Some(orig) => {
            draft.value.title != orig.title
                || draft.value.notes != orig.notes
                || draft.value.calendar_id != orig.calendar_id
                || draft.value.timing != orig.timing
                || draft.value.repeat != orig.repeat
        }
        None => {
            !draft.value.title.trim().is_empty()
                || !draft.value.notes.is_empty()
                || draft.value.repeat != Repeat::None
        }
    }
}

pub fn commit_draft(doc: &mut CalendarDocument, draft: &EventDraft) -> Result<EventId, String> {
    commit_with_budget(doc, draft, crate::storage::MAX_DOCUMENT_BYTES)
}

fn commit_with_budget(doc: &mut CalendarDocument, draft: &EventDraft, budget: usize) -> Result<EventId, String> {
    if doc.events.len() >= MAX_MASTERS && draft.editing.is_none() {
        return Err("too many events".into());
    }
    validate_title(&draft.value.title)?;
    validate_notes(&draft.value.notes)?;
    validate_timing(draft.value.timing)?;
    if calendar_by_id(doc, draft.value.calendar_id).is_none() {
        return Err("unknown calendar".into());
    }
    let mut candidate = doc.clone();
    let id = if let Some(id) = draft.editing {
        let Some(slot) = candidate.events.iter_mut().find(|e| e.id == id) else {
            return Err("event is gone".into());
        };
        *slot = CalendarEvent { id, ..draft.value.clone() };
        id
    } else {
        let id = EventId(doc.next_event_id);
        candidate.next_event_id = doc.next_event_id.checked_add(1).ok_or("Event IDs exhausted")?;
        candidate.events.push(CalendarEvent { id, ..draft.value.clone() });
        id
    };
    candidate.revision = doc.revision.checked_add(1).ok_or("Revision limit reached")?;
    crate::storage::encode_with_budget(&candidate, budget)?;
    *doc = candidate;
    Ok(id)
}

pub fn delete_event(doc: &mut CalendarDocument, id: EventId) -> bool {
    let Some(index) = doc.events.iter().position(|event| event.id == id) else { return false };
    let Some(next) = doc.revision.checked_add(1) else { return false };
    doc.events.remove(index);
    doc.revision = next;
    true
}

pub fn set_calendar_visible(doc: &mut CalendarDocument, id: CalendarId, visible: bool) -> bool {
    let Some(index) = doc.calendars.iter().position(|c| c.id == id) else { return false };
    if doc.calendars[index].visible == visible { return false; }
    let Some(next) = doc.revision.checked_add(1) else { return false };
    let mut candidate = doc.clone();
    candidate.calendars[index].visible = visible;
    candidate.revision = next;
    if crate::storage::encode(&candidate).is_err() { return false; }
    *doc = candidate;
    true
}

pub fn visible_calendar_count(doc: &CalendarDocument) -> usize {
    doc.calendars.iter().filter(|c| c.visible).count()
}

/// Month-grid chips: up to `slots` events, last slot reserved for `+N more`.
pub fn day_chips<'a>(occs: &'a [Occurrence], slots: usize) -> (Vec<&'a Occurrence>, usize) {
    if occs.len() <= slots {
        return (occs.iter().collect(), 0);
    }
    let shown = slots.saturating_sub(1);
    (occs.iter().take(shown).collect(), occs.len() - shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::seed;

    fn timed(day: Day, sh: u32, sm: u32, eh: u32, em: u32) -> Timing {
        Timing::Timed {
            start: LocalMinute::from_hm(day, sh, sm).unwrap(),
            end: LocalMinute::from_hm(day, eh, em).unwrap(),
        }
    }

    fn ev(id: u32, timing: Timing, repeat: Repeat) -> CalendarEvent {
        CalendarEvent {
            id: EventId(id),
            calendar_id: CAL_WORK,
            title: format!("E{id}"),
            timing,
            repeat,
            notes: String::new(),
        }
    }

    #[test]
    fn daily_weekly_monthly_yearly_and_month_end_recovery() {
        let jan31 = civil::from_ymd(2024, 1, 31);
        let monthly = ev(1, timed(jan31, 15, 0, 16, 0), Repeat::Monthly);
        let list = expand_range(
            &[monthly.clone()],
            civil::from_ymd(2024, 1, 1),
            civil::from_ymd(2024, 4, 1),
            20,
        )
        .unwrap();
        let starts: Vec<_> = list
            .items
            .iter()
            .map(|o| civil::to_ymd(o.timing.start_day()))
            .collect();
        assert!(starts.contains(&(2024, 1, 31)));
        assert!(starts.contains(&(2024, 2, 29)));
        assert!(starts.contains(&(2024, 3, 31)));

        let feb29 = civil::from_ymd(2024, 2, 29);
        let yearly = ev(
            2,
            Timing::AllDay {
                start: feb29,
                end_exclusive: feb29 + 1,
            },
            Repeat::Yearly,
        );
        let y2024 = expand_range(
            &[yearly.clone()],
            civil::from_ymd(2024, 2, 1),
            civil::from_ymd(2024, 3, 1),
            8,
        )
        .unwrap();
        assert_eq!(
            civil::to_ymd(y2024.items[0].timing.start_day()),
            (2024, 2, 29)
        );
        let y2025 = expand_range(
            &[yearly.clone()],
            civil::from_ymd(2025, 2, 1),
            civil::from_ymd(2025, 3, 1),
            8,
        )
        .unwrap();
        assert_eq!(
            civil::to_ymd(y2025.items[0].timing.start_day()),
            (2025, 2, 28)
        );
        let y2028 = expand_range(
            &[yearly],
            civil::from_ymd(2028, 2, 1),
            civil::from_ymd(2028, 3, 1),
            8,
        )
        .unwrap();
        assert_eq!(
            civil::to_ymd(y2028.items[0].timing.start_day()),
            (2028, 2, 29)
        );

        let monday = civil::from_ymd(2026, 6, 1);
        let weekly = ev(3, timed(monday, 9, 30, 9, 45), Repeat::Weekly);
        let list = expand_range(&[weekly], monday, monday + 21, 10).unwrap();
        assert_eq!(list.items.len(), 3);
        assert_eq!(list.items[1].timing.start_day(), monday + 7);

        let daily = ev(4, timed(monday, 8, 0, 9, 0), Repeat::Daily);
        let list = expand_range(&[daily], monday, monday + 5, 10).unwrap();
        assert_eq!(list.items.len(), 5);
    }

    #[test]
    fn seeking_a_decades_old_series_stays_bounded() {
        let origin = civil::from_ymd(1970, 1, 5); // a Monday
        let weekly = ev(1, timed(origin, 9, 30, 9, 45), Repeat::Weekly);
        let start = civil::from_ymd(2026, 9, 7);
        let list = expand_range(&[weekly], start, start + 7, 20).unwrap();
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].timing.start_day(), start);
        assert!(!list.truncated);
    }

    #[test]
    fn midnight_overnight_and_multiday_intersections() {
        let d = civil::from_ymd(2026, 9, 9);
        let midnight = ev(
            1,
            Timing::Timed {
                start: LocalMinute::from_hm(d, 22, 0).unwrap(),
                end: LocalMinute::from_hm(d + 1, 0, 0).unwrap(),
            },
            Repeat::None,
        );
        assert!(midnight.timing.intersects_day(d));
        assert!(!midnight.timing.intersects_day(d + 1));

        let overnight = ev(
            2,
            Timing::Timed {
                start: LocalMinute::from_hm(d, 22, 0).unwrap(),
                end: LocalMinute::from_hm(d + 1, 1, 0).unwrap(),
            },
            Repeat::None,
        );
        assert!(overnight.timing.intersects_day(d));
        assert!(overnight.timing.intersects_day(d + 1));
        assert!(!overnight.timing.intersects_day(d + 2));

        let multi = ev(
            3,
            Timing::AllDay {
                start: d,
                end_exclusive: d + 3,
            },
            Repeat::None,
        );
        assert!(multi.timing.intersects_day(d));
        assert!(multi.timing.intersects_day(d + 2));
        assert!(!multi.timing.intersects_day(d + 3));
        let list = expand_range(&[multi], d + 1, d + 2, 10).unwrap();
        assert_eq!(list.items.len(), 1);
        let _ = midnight;
    }

    #[test]
    fn overlap_lanes_cover_the_fixture_shapes() {
        let mk = |i, s, e| LaneInterval {
            index: i,
            start: s,
            end: e,
            event_id: EventId(i as u32 + 1),
        };
        // Equal starts.
        let a = assign_lanes(vec![mk(0, 0, 60), mk(1, 0, 30)]);
        assert_eq!(a[0].lanes, 2);
        assert_ne!(a[0].lane, a[1].lane);
        // Nesting.
        let a = assign_lanes(vec![mk(0, 0, 120), mk(1, 30, 60)]);
        assert_eq!(a[0].lanes, 2);
        // Touching endpoints share a lane.
        let a = assign_lanes(vec![mk(0, 0, 60), mk(1, 60, 120)]);
        assert_eq!(a[0].lane, a[1].lane);
        assert_eq!(a[0].lanes, 1);
        // Transitive group: A overlaps B, B overlaps C.
        let a = assign_lanes(vec![mk(0, 0, 50), mk(1, 40, 90), mk(2, 80, 130)]);
        assert!(a.iter().all(|x| x.lanes >= 2));
        // Permutation-stable: reverse input order, same lanes by index.
        let fwd = assign_lanes(vec![mk(0, 0, 60), mk(1, 0, 30), mk(2, 90, 120)]);
        let rev = assign_lanes(vec![mk(2, 90, 120), mk(1, 0, 30), mk(0, 0, 60)]);
        assert_eq!(fwd, rev);
    }

    #[test]
    fn timeline_rects_and_hit_resolution_at_target_sizes() {
        let d = civil::from_ymd(2026, 9, 9);
        let occs = vec![
            Occurrence {
                key: OccurrenceKey {
                    event_id: EventId(1),
                    start_day: d,
                },
                timing: timed(d, 9, 0, 10, 0),
            },
            Occurrence {
                key: OccurrenceKey {
                    event_id: EventId(2),
                    start_day: d,
                },
                timing: timed(d, 9, 30, 10, 30),
            },
        ];
        // Wide week: 1019 content, 56 gutter, 7 days.
        let days: Vec<Day> = (0..7).map(|i| d - civil::weekday(d) as i32 + i).collect();
        let week = timed_rects_for_days(&occs, &days, 1019.0, 56.0);
        assert!(week.iter().any(|r| r.h >= MIN_BLOCK_HEIGHT));
        // Compact day 402: gutter 52, right inset already out of width.
        let day_rects = timed_rects_for_days(&occs, &[d], 402.0 - 12.0, 52.0);
        assert_eq!(day_rects.len(), 2);
        assert!(day_rects[0].lanes >= 2 || day_rects[1].lanes >= 2);
        // Short landscape week.
        let short = timed_rects_for_days(&occs, &days, 874.0, 56.0);
        assert!(!short.is_empty());
        let hit = hit_timed(
            &day_rects,
            &[d],
            day_rects[0].x + 1.0,
            day_rects[0].y + 1.0,
            44.0,
        );
        assert!(matches!(hit, HitResult::Event(_) | HitResult::Ambiguous(_)));
        assert_eq!(
            hit_timed(&day_rects, &[d], 0.0, 0.0, 44.0),
            HitResult::Empty
        );
    }

    #[test]
    fn draft_validation_duration_all_day_cancel_and_series() {
        let d = civil::from_ymd(2026, 9, 9);
        let original = ev(7, timed(d, 9, 0, 10, 0), Repeat::Weekly);
        let mut draft = EventDraft {
            editing: Some(EventId(7)),
            value: original.clone(),
            original: Some(original.clone()),
            end_was_edited: false,
        };
        let cals = vec![Calendar {
            id: CAL_WORK,
            name: "Work".into(),
            colour: CalendarColour::Work,
            visible: true,
        }];
        let mut fields = DraftFields::from_event(&original);
        fields.start_date = "2026-09-10".into();
        fields.start_time = "11:00".into();
        let errors = apply_draft_fields(&mut draft, &fields, &cals);
        assert!(errors.is_empty());
        match draft.value.timing {
            Timing::Timed { start, end } => {
                assert_eq!(start.format_hm(), "11:00");
                assert_eq!(end.format_hm(), "12:00");
            }
            _ => panic!("expected timed"),
        }
        fields.all_day = true;
        fields.end_date = "2026-09-10".into();
        apply_draft_fields(&mut draft, &fields, &cals);
        match draft.value.timing {
            Timing::AllDay {
                start,
                end_exclusive,
            } => {
                assert_eq!(start, civil::from_ymd(2026, 9, 10));
                assert_eq!(end_exclusive, civil::from_ymd(2026, 9, 11));
            }
            _ => panic!("expected all-day"),
        }
        fields.title = String::new();
        let errors = apply_draft_fields(&mut draft, &fields, &cals);
        assert!(errors.title.is_some());
        // Cancel restores original.
        draft.value = draft.original.clone().unwrap();
        assert_eq!(draft.value, original);
        assert_eq!(original.repeat, Repeat::Weekly);
        let mut doc = CalendarDocument {
            schema_version: 1,
            revision: 1,
            seed_version: 1,
            seed_anchor: d,
            next_event_id: 8,
            calendars: cals.clone(),
            events: vec![original.clone()],
            preferences: Preferences {
                wide_mode: CalendarMode::Month,
                default_calendar: CAL_WORK,
            },
        };
        draft.value.title = "Series title".into();
        commit_draft(&mut doc, &draft).unwrap();
        assert_eq!(doc.events[0].title, "Series title");
        assert_eq!(doc.events[0].repeat, Repeat::Weekly);
        assert!(delete_event(&mut doc, EventId(7)));
        assert!(doc.events.is_empty());
    }

    #[test]
    fn search_bounds_and_hidden_calendars() {
        let doc = seed(civil::from_ymd(2026, 9, 9));
        let empty = search(&doc, "   ", doc.seed_anchor, true);
        assert!(empty.items.is_empty());
        let hits = search(&doc, "standup", doc.seed_anchor, true);
        assert!(!hits.items.is_empty());
        let mut hidden = doc.clone();
        set_calendar_visible(&mut hidden, CAL_WORK, false);
        let ui = search(&hidden, "standup", hidden.seed_anchor, true);
        assert!(ui.items.is_empty());
        let all = search(&hidden, "standup", hidden.seed_anchor, false);
        assert!(!all.items.is_empty());
    }

    #[test]
    fn range_cap_and_ui_expansion_cap() {
        let d = 0;
        let daily = ev(1, timed(d, 9, 0, 10, 0), Repeat::Daily);
        assert!(expand_range(&[daily.clone()], 0, 400, 10).is_err());
        let list = expand_range(&[daily], 0, 10, 3).unwrap();
        assert_eq!(list.items.len(), 3);
        assert!(list.truncated);
    }
    #[test]
    fn old_daily_and_weekly_series_fill_the_entire_requested_range() {
        let start = civil::from_ymd(2026, 9, 9);
        for (repeat, step) in [(Repeat::Daily, 1), (Repeat::Weekly, 7)] {
            let anchor = civil::from_ymd(2024, 1, 1);
            let event = ev(1, timed(anchor, 9, 0, 10, 0), repeat);
            let list = expand_range(&[event], start, start + 31, 100).unwrap();
            let expected: Vec<_> = (start..start+31).filter(|d| (d-anchor)%step == 0).collect();
            assert_eq!(list.items.iter().map(|o| o.timing.start_day()).collect::<Vec<_>>(), expected);
            assert!(!list.truncated);
        }
    }

    #[test]
    fn filtering_precedes_limits_and_keeps_earliest_matches() {
        let today = civil::from_ymd(2026, 9, 9);
        let mut doc = seed(today);
        doc.events = (1..=12).map(|id| ev(id, timed(today-90, 9, 0, 10, 0), Repeat::Daily)).collect();
        let mut found = ev(13, timed(today-90, 11, 0, 12, 0), Repeat::Daily);
        found.title = "Réunion 日本語".into();
        doc.events.push(found);
        let results = search(&doc, "réunion", today, true);
        assert_eq!(results.items.len(), SEARCH_LIMIT);
        assert!(results.items.iter().all(|o| o.key.event_id == EventId(13)));
        assert_eq!(results.items[0].key.start_day, today-90);
        assert_eq!(results.items[99].key.start_day, today+9);
        assert!(results.truncated);
        doc.events[12].repeat = Repeat::None;
        let results = search(&doc, "日本語", today, true);
        assert_eq!(results.items.len(), 1);
        assert!(!results.truncated);
        let mut reversed = vec![ev(1, timed(today+3, 9, 0, 10, 0), Repeat::None), ev(2, timed(today, 9, 0, 10, 0), Repeat::None)];
        let forward = expand_range(&reversed, today, today+5, 1).unwrap();
        reversed.reverse();
        assert_eq!(forward, expand_range(&reversed, today, today+5, 1).unwrap());
        assert_eq!(forward.items[0].key.start_day, today);
        assert!(forward.truncated);
    }

    #[test]
    fn upcoming_groups_dates_before_all_day_priority() {
        let today = civil::from_ymd(2026, 9, 9);
        let doc = seed(today);
        let list = occurrences_in_range(&doc, today, today+31, true, UI_EXPAND_CAP);
        assert!(list.items.windows(2).all(|w| w[0].timing.start_day() <= w[1].timing.start_day()));
        let timed = ev(1, timed(today, 9, 0, 10, 0), Repeat::None);
        let all_day = ev(2, Timing::AllDay {start:today, end_exclusive:today+1}, Repeat::None);
        let list = expand_range(&[timed, all_day], today, today+1, 10).unwrap();
        assert_eq!(list.items[0].key.event_id, EventId(2));
    }

    #[test]
    fn midnight_all_day_toggle_preserves_the_half_open_date_span() {
        let today = civil::from_ymd(2026, 9, 9);
        let doc = seed(today);
        for minute in [0, 1] {
            let event = ev(1, Timing::Timed { start: LocalMinute::from_hm(today,22,0).unwrap(), end:LocalMinute::new(today+1,minute).unwrap() }, Repeat::None);
            let mut fields = DraftFields::from_event(&event);
            fields.set_all_day(true);
            let mut draft = EventDraft { editing:Some(event.id), value:event.clone(), original:Some(event.clone()), end_was_edited:true };
            assert!(apply_draft_fields(&mut draft, &fields, &doc.calendars).is_empty());
            assert_eq!(draft.value.timing, event.timing.to_all_day().unwrap());
            assert_eq!(fields.end_date, civil::format_iso(today + i32::from(minute > 0)));
            fields.set_all_day(false);
            assert!(apply_draft_fields(&mut draft, &fields, &doc.calendars).is_empty());
            assert_eq!(draft.value.timing, event.timing);
        }
    }

    #[test]
    fn draft_date_and_time_fields_reject_multibyte_input_without_panicking() {
        let doc = seed(civil::from_ymd(2026, 9, 9));
        for text in ["202é-09-9", "2026-😀-9", "日本語", "é9:00", "09:é"] {
            let event = doc.events[0].clone();
            let mut fields = DraftFields::from_event(&event);
            fields.all_day = false;
            fields.start_date = text.into();
            fields.end_date = text.into();
            fields.start_time = text.into();
            fields.end_time = text.into();
            let mut draft = EventDraft {editing:Some(event.id),value:event,original:None,end_was_edited:true};
            let errors = apply_draft_fields(&mut draft, &fields, &doc.calendars);
            assert!(errors.start.is_some() && errors.end.is_some());
        }
    }


    #[test]
    fn month_seek_covers_both_lookback_and_full_leap_year() {
        let start = civil::from_ymd(2023, 1, 1);
        let master = ev(1, Timing::AllDay { start, end_exclusive: start + 365 }, Repeat::Monthly);
        let year = start + 365;
        let result = expand_range(&[master], year, year + 366, 24).unwrap();
        assert!(!result.truncated);
        assert_eq!(result.items.len(), 23);
        assert_eq!(result.items[0].key.start_day, civil::from_ymd(2023, 2, 1));
        assert_eq!(result.items[22].key.start_day, civil::from_ymd(2024, 12, 1));
    }

    #[test]
    fn reordered_and_sparse_calendar_ids_and_notes_errors() {
        let mut doc = seed(0);
        doc.calendars.reverse();
        doc.calendars[1].id = CalendarId(75);
        let mut event = ev(1, timed(0, 9, 0, 10, 0), Repeat::None);
        event.calendar_id = CalendarId(75);
        let mut fields = DraftFields::from_event(&event);
        let mut draft = EventDraft { editing: Some(event.id), value: event.clone(), original: Some(event), end_was_edited: true };
        fields.notes = "x".repeat(MAX_NOTES_SCALARS + 1);
        let errors = apply_draft_fields(&mut draft, &fields, &doc.calendars);
        assert!(errors.notes.is_some() && errors.title.is_none());
        assert_eq!(draft.value.calendar_id, CalendarId(75));
        doc.calendars.remove(1);
        assert!(apply_draft_fields(&mut draft, &fields, &doc.calendars).calendar.is_some());
    }

    #[test]
    fn final_day_and_checked_commit_round_trip() {
        let mut doc = seed(0);
        let day = last_day();
        let event = ev(0, Timing::AllDay { start: day, end_exclusive: day + 1 }, Repeat::None);
        let mut draft = EventDraft { editing: None, value: event, original: None, end_was_edited: true };
        commit_draft(&mut doc, &draft).unwrap();
        let bytes = crate::storage::encode(&doc).unwrap();
        assert_eq!(crate::storage::decode(&bytes).unwrap(), doc);
        assert!(!String::from_utf8(bytes).unwrap().contains("10000-01-01"));
        draft.value.timing = timed(day + 1, 0, 0, 1, 0);
        assert!(commit_draft(&mut doc, &draft).is_err());
        draft.value.timing = timed(day, 0, 0, 1, 0);
        let before = doc.clone();
        let budget = crate::storage::encode(&doc).unwrap().len();
        assert!(commit_with_budget(&mut doc, &draft, budget).is_err());
        assert_eq!(doc, before);
        doc.next_event_id = u32::MAX;
        let before = doc.clone();
        assert!(commit_draft(&mut doc, &draft).is_err());
        assert_eq!(doc, before);
    }

    #[test]
    fn short_blocks_respect_time_and_day_boundaries_even_for_touch() {
        let events = [
            ev(1, timed(0, 9, 0, 9, 15), Repeat::None),
            ev(2, timed(0, 9, 15, 9, 30), Repeat::None),
            ev(3, Timing::Timed { start: LocalMinute::new(0, 1439).unwrap(),
                end: LocalMinute::new(1, 0).unwrap() }, Repeat::None),
        ];
        let list = expand_range(&events, 0, 2, 3).unwrap();
        let rects = timed_rects_for_days(&list.items, &[0, 1], 120.0, 56.0);
        assert_eq!(rects[0].y + rects[0].h, rects[1].y);
        assert_eq!(rects[2].y + rects[2].h, TIMELINE_CONTENT_HEIGHT);
        assert_eq!(hit_timed(&rects, &[0, 1], 70.0, rects[1].y, 44.0), HitResult::Event(rects[1].key));
        assert_eq!(hit_timed(&rects, &[0, 1], 89.0, rects[1].y, 44.0), HitResult::Empty);
    }
}
