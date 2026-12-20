use makepad_civil_time::{self as civil, LocalDateTime};
use makepad_widgets::*;
use makepad_widgets::makepad_micro_serde::*;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

pub const DAILY: u8 = 0x7f;
pub const WEEKDAYS: u8 = 0x1f;
// Ring a crossed deadline for up to fifteen minutes after sleep. Older
// occurrences expire, including a one-shot or an overdue snooze.
const LATE: i64 = 15 * 60;
type Zone = fn(i64) -> LocalDateTime;

#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct AlarmSpec {
    pub id: u64,
    pub hour: u32,
    pub minute: u32,
    pub label: String,
    pub enabled: bool,
    /// Monday is bit zero, zero means once. Older books omitted this (daily).
    pub days: Option<u8>,
    /// Earliest eligible instant of this schedule, and the last occurrence
    /// claimed (alarm ID + local day). Neither clock rollback nor a fold
    /// may re-open that occurrence, even after a restart.
    armed: Option<i64>,
    through: Option<i32>,
    snooze: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alert {
    Alarm(u64),
    Timer,
}

#[derive(Clone, Copy, Debug)]
struct Occurrence {
    day: i32,
    instant: i64,
}

// Resolve the civil time using offsets on either side of the day. In a
// repeated hour take the earlier instant. In a gap take the first valid
// minute afterwards, so the alarm still sounds on the intended day.
fn resolve(wall: i64, zone: Zone) -> i64 {
    let a = wall - zone(wall - 86400).offset as i64;
    let b = wall - zone(wall + 86400).offset as i64;
    let (mut lo, mut hi) = (a.min(b), a.max(b));
    let local = |t| t + zone(t).offset as i64;
    if lo == hi || local(lo) == wall { return lo; }
    if local(hi) == wall { return hi; }
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if local(mid) < wall { lo = mid; } else { hi = mid; }
    }
    hi
}

impl AlarmSpec {
    pub fn time(&self) -> String { format!("{:02}:{:02}", self.hour, self.minute) }

    pub fn repeat(&self) -> String {
        match self.days.unwrap_or(DAILY) {
            0 => "Once".into(),
            DAILY => "Every day".into(),
            WEEKDAYS => "Weekdays".into(),
            96 => "Weekends".into(),
            days => (0..7).filter(|d| days & (1 << d) != 0).map(|d| civil::WEEKDAY_ABBR[d]).collect::<Vec<_>>().join(" "),
        }
    }

    fn next(&self, since: i64, zone: Zone) -> Option<Occurrence> {
        if !self.enabled { return None; }
        if let Some(instant) = self.snooze {
            return Some(Occurrence { instant, day: zone(instant).day_number() });
        }
        let days = self.days.unwrap_or(DAILY);
        if days > DAILY { return None; }
        // A one-shot is anchored to its creation instant, never to the
        // latest wake. Recurring schedules seek straight to the late window.
        let armed = self.armed.unwrap_or(since);
        let start = if days == 0 { armed } else { since.max(armed) };
        let mut day = zone(start).day_number();
        if let Some(through) = self.through {
            if days == 0 { return None; }
            day = day.max(through.checked_add(1)?);
        }
        loop {
            if days == 0 || days & (1 << civil::weekday(day)) != 0 {
                let wall = day as i64 * 86400 + (self.hour * 3600 + self.minute * 60) as i64;
                let instant = resolve(wall, zone);
                if instant >= start { return Some(Occurrence { day, instant }); }
            }
            day = day.checked_add(1)?;
        }
    }
}

#[derive(Default)]
pub struct AlarmBook {
    specs: Vec<AlarmSpec>,
    next_id: u64,
    alerts: VecDeque<Alert>,
    next: Option<(usize, Occurrence)>,
    // Offset at the last sample and at the scheduled instant. Rechecking
    // both distinguishes travel from a normal DST transition.
    sample: Option<(i64, i32, Option<i32>)>,
}

impl AlarmBook {
    pub fn specs(&self) -> &[AlarmSpec] { &self.specs }
    pub fn find(&self, id: u64) -> Option<&AlarmSpec> { self.specs.iter().find(|a| a.id == id) }

    pub(crate) fn save(&mut self, id: Option<u64>, hour: u32, minute: u32, label: String, days: u8, now: i64) {
        let armed = Some(now);
        if let Some(id) = id {
            let Some(a) = self.specs.iter_mut().find(|a| a.id == id) else { return };
            if (a.hour, a.minute, a.days.unwrap_or(DAILY)) != (hour, minute, days) {
                if a.days == Some(0) && a.through.is_some() { a.enabled = true; }
                a.armed = armed;
                a.through = None;
                a.snooze = None;
                self.alerts.retain(|alert| *alert != Alert::Alarm(id));
            }
            a.hour = hour;
            a.minute = minute;
            a.days = Some(days);
            a.label = label;
        } else {
            // A sparse imported book may already use the highest ID.
            let id = if self.next_id < u64::MAX - 1 {
                self.next_id += 1;
                self.next_id
            } else {
                let used: HashSet<_> = self.specs.iter().map(|a| a.id).collect();
                (1..u64::MAX).find(|n| !used.contains(n)).unwrap()
            };
            self.specs.push(AlarmSpec {
                id, hour, minute, label, enabled: true,
                days: Some(days), armed, through: None, snooze: None,
            });
        }
        self.sample = None;
    }

    pub fn toggle(&mut self, id: u64, now: i64) {
        if let Some(a) = self.specs.iter_mut().find(|a| a.id == id) {
            a.enabled = !a.enabled;
            a.snooze = None;
            if a.enabled {
                a.armed = Some(now);
                if a.days == Some(0) { a.through = None; }
            }
            self.alerts.retain(|alert| *alert != Alert::Alarm(id));
            self.sample = None;
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.specs.retain(|a| a.id != id);
        self.alerts.retain(|alert| *alert != Alert::Alarm(id));
        self.sample = None;
    }

    pub fn tick(&mut self, now: i64) -> bool { self.tick_at(now, civil::local_or_utc) }

    fn tick_at(&mut self, now: i64, zone: Zone) -> bool {
        let offset = |instant| zone(instant).offset;
        let due_offset = self.next.map(|(_, at)| offset(at.instant));
        if let Some((prev, old_offset, expected)) = self.sample {
            if now >= prev && offset(prev) == old_offset && due_offset == expected
                && self.next.is_none_or(|(_, at)| at.instant > now) {
                return false;
            }
        }
        self.next = None;
        let mut changed = false;
        let mut newly_due = Vec::new();
        for (index, alarm) in self.specs.iter_mut().enumerate() {
            if !alarm.enabled { continue; }
            // An expired snooze must not mask a later regular occurrence
            // that is still in the late window after a long sleep.
            if alarm.snooze.is_some_and(|at| at < now - LATE) {
                alarm.snooze = None;
                changed = true;
                if alarm.days == Some(0) {
                    alarm.enabled = false;
                    continue;
                }
            }
            let mut occurrence = alarm.next(now - LATE, zone);
            if let Some(at) = occurrence.filter(|at| at.instant <= now) {
                changed = true;
                if alarm.snooze.take().is_none() { alarm.through = Some(at.day); }
                if alarm.days == Some(0) { alarm.enabled = false; }
                if at.instant >= now - LATE {
                    newly_due.push((at.instant, alarm.id));
                }
                occurrence = alarm.next(now + 1, zone);
            }
            if let Some(at) = occurrence {
                if self.next.is_none_or(|(_, first)| at.instant < first.instant) {
                    self.next = Some((index, at));
                }
            }
        }
        newly_due.sort_unstable();
        let mut ringing: HashSet<_> = self.alerts.iter().filter_map(|alert| match alert {
            Alert::Alarm(id) => Some(*id),
            Alert::Timer => None,
        }).collect();
        for (_, id) in newly_due {
            if ringing.insert(id) { self.alerts.push_back(Alert::Alarm(id)); }
        }
        self.sample = Some((now, offset(now), self.next.map(|(_, at)| offset(at.instant))));
        changed
    }

    pub fn next(&self) -> Option<(&AlarmSpec, i64)> {
        let (index, at) = self.next?;
        Some((self.specs.get(index)?, at.instant))
    }
    pub(crate) fn clear_alerts(&mut self) { self.alerts.clear(); }
    pub(crate) fn clear_timer_alerts(&mut self) { self.alerts.retain(|alert| *alert != Alert::Timer); }
    pub fn active(&self) -> Option<Alert> { self.alerts.front().copied() }
    pub fn timer_expired(&mut self) { self.alerts.push_back(Alert::Timer); }
    pub fn dismiss(&mut self, snooze: bool, now: i64) -> Option<Alert> {
        let alert = self.alerts.pop_front()?;
        if let Alert::Alarm(id) = alert {
            if snooze {
                if let Some(alarm) = self.specs.iter_mut().find(|a| a.id == id) {
                    alarm.enabled = true;
                    alarm.snooze = Some(now + 300);
                    self.sample = None;
                }
            }
        }
        Some(alert)
    }

    pub fn encode(&self) -> Vec<u8> { self.specs.serialize_json().into_bytes() }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let specs = Vec::<AlarmSpec>::deserialize_json_strict(std::str::from_utf8(bytes).ok()?).ok()?;
        let last_day = civil::from_ymd(9999, 12, 31);
        let mut ids = HashSet::new();
        let mut next_id = 0;
        for a in &specs {
            if a.id == 0 || a.id == u64::MAX || !ids.insert(a.id) || a.hour >= 24 || a.minute >= 60
                || a.label.len() > 512 || a.days.is_some_and(|days| days > DAILY)
                || a.days == Some(0) && a.armed.is_none()
                || [a.armed, a.snooze].into_iter().flatten().any(|t| !(0..(last_day as i64 + 1) * 86400).contains(&t))
                || a.through.is_some_and(|day| !(-1..=last_day).contains(&day)) {
                return None;
            }
            next_id = next_id.max(a.id);
        }
        Some(Self { specs, next_id, ..Default::default() })
    }
}

/// One persistent audio callback. The UI changes only its atomic gate.
pub fn install_sound(cx: &mut Cx, gate: Arc<AtomicBool>) {
    let mut time = 0.0;
    cx.audio_output(0, move |info, output| {
        render(&gate, &mut time, info.sample_rate.max(1.0), output);
    });
}

fn render(gate: &AtomicBool, time: &mut f64, rate: f64, output: &mut AudioBuffer) {
    output.zero();
    if !gate.load(Ordering::Relaxed) { *time = 0.0; return; }
    for frame in 0..output.frame_count() {
        let beat = *time % 1.6;
        let pulse = beat % 0.4;
        let envelope = if beat < 1.2 && pulse < 0.24 { (std::f64::consts::PI * pulse / 0.24).sin().powi(2) } else { 0.0 };
        let sample = ((*time * std::f64::consts::TAU * 660.0).sin() * envelope * 0.12) as f32;
        for channel in 0..output.channel_count() { output.channel_mut(channel)[frame] = sample; }
        *time += 1.0 / rate;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use civil::utc;

    const SEVEN: i64 = 7 * 3600;

    #[test]
    fn alarms_ring_independently_once_per_day_and_remove_by_stable_id() {
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, "Morning".into(), DAILY, 0);
        book.save(None, 7, 1, "Tea".into(), DAILY, 0);
        book.tick_at(SEVEN, utc);
        assert_eq!(book.active(), Some(Alert::Alarm(1)));
        book.dismiss(false, SEVEN);
        book.tick_at(SEVEN, utc);
        assert_eq!(book.active(), None);
        book.tick_at(SEVEN + 60, utc);
        assert_eq!(book.active(), Some(Alert::Alarm(2)));
        book.remove(1);
        assert_eq!(book.specs()[0].id, 2);
        book.remove(2);
        assert_eq!(book.active(), None);
    }

    #[test]
    fn missed_minute_backward_clock_restart_and_edit_after_fire() {
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, String::new(), DAILY, SEVEN - 60);
        book.tick_at(SEVEN - 60, utc);
        assert_eq!(book.next().unwrap().1, SEVEN);
        assert!(book.tick_at(SEVEN + 60, utc));
        assert_eq!(book.dismiss(false, SEVEN + 60), Some(Alert::Alarm(1)));
        let mut book = AlarmBook::decode(&book.encode()).unwrap();
        for now in [SEVEN, SEVEN - 120, SEVEN + 30] {
            book.tick_at(now, utc);
            assert_eq!(book.active(), None);
            assert_eq!(book.next().unwrap().1, SEVEN + 86400);
        }
        book.save(Some(1), 8, 0, String::new(), DAILY, SEVEN + 30);
        assert!(book.tick_at(8 * 3600, utc));
        assert_eq!(book.active(), Some(Alert::Alarm(1)));
    }

    #[test]
    fn arming_after_the_minute_boundary_and_waking_past_a_snooze() {
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, String::new(), DAILY, SEVEN + 1);
        book.tick_at(SEVEN + 1, utc);
        assert_eq!(book.active(), None);
        assert_eq!(book.next().unwrap().1, SEVEN + 86400);
        book.tick_at(SEVEN + 86400, utc);
        book.dismiss(true, SEVEN + 86400);
        book.tick_at(SEVEN + 172800 + 60, utc);
        assert_eq!(book.active(), Some(Alert::Alarm(1)));
    }

    #[test]
    fn one_shot_and_weekday_mask_seek_past_expired_deadlines() {
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, String::new(), 0, 0);
        book.save(None, 7, 0, String::new(), WEEKDAYS, 0);
        book.tick_at(SEVEN + LATE + 1, utc);
        assert_eq!(book.active(), None);
        assert!(!book.specs()[0].enabled);
        assert_eq!(book.next().unwrap().1, SEVEN + 86400);
        // Day zero is Thursday, the next weekday after Friday is Monday.
        book.tick_at(SEVEN + 86400, utc);
        assert_eq!(book.next().unwrap().1, SEVEN + 4 * 86400);
    }

    #[test]
    fn snoozing_one_alarm_does_not_change_another_and_disabling_cancels_it() {
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, String::new(), DAILY, 0);
        book.save(None, 8, 0, String::new(), DAILY, 0);
        book.tick_at(SEVEN, utc);
        book.dismiss(true, SEVEN);
        assert!(book.specs()[0].snooze.is_some() && book.specs()[1].snooze.is_none());
        book.toggle(1, SEVEN);
        assert_eq!(book.specs()[0].snooze, None);
        book.tick_at(SEVEN + 400, utc);
        assert_eq!(book.active(), None);
    }

    #[test]
    fn one_shot_snooze_survives_midnight_and_restart() {
        let mut book = AlarmBook::default();
        book.save(None, 23, 59, String::new(), 0, 0);
        book.tick_at(86340, utc);
        assert_eq!(book.dismiss(true, 86340), Some(Alert::Alarm(1)));
        let mut book = AlarmBook::decode(&book.encode()).unwrap();
        book.tick_at(86400, utc);
        assert_eq!(book.next().unwrap().1, 86640);
        book.tick_at(86640, utc);
        assert_eq!(book.dismiss(false, 86640), Some(Alert::Alarm(1)));
        assert_eq!(book.next(), None);
    }

    #[test]
    fn stop_and_snooze_pop_only_the_displayed_alarm_or_timer() {
        let mut book = AlarmBook::default();
        for _ in 0..2 { book.save(None, 7, 0, String::new(), DAILY, 0); }
        book.tick_at(SEVEN, utc);
        book.timer_expired();
        assert_eq!(book.dismiss(false, SEVEN), Some(Alert::Alarm(1)));
        assert_eq!(book.dismiss(true, SEVEN), Some(Alert::Alarm(2)));
        assert_eq!(book.active(), Some(Alert::Timer));
        book.tick_at(SEVEN + 300, utc);
        assert_eq!(book.dismiss(false, SEVEN + 300), Some(Alert::Timer));
        assert_eq!(book.active(), Some(Alert::Alarm(2)));
    }

    #[test]
    fn persisted_alarms_keep_ids_and_settings_without_resuming_a_ring() {
        let bytes = br#"[{"id":7,"hour":6,"minute":30,"label":"Early train","enabled":true}]"#;
        let mut book = AlarmBook::decode(bytes).unwrap();
        assert_eq!(book.find(7).unwrap().repeat(), "Every day");
        for _ in 0..1000 { book.save(None, 6, 30, "x".repeat(300), DAILY, 0); }
        let mut restored = AlarmBook::decode(&book.encode()).unwrap();
        assert_eq!(restored.specs().len(), 1001);
        assert_eq!(restored.specs(), book.specs());
        assert_eq!(restored.active(), None);
        restored.save(None, 9, 0, String::new(), DAILY, 0);
        assert_eq!(restored.specs().last().unwrap().id, 1008);
    }

    #[test]
    fn zone_change_rebases_and_gap_and_fold_fire_once() {
        let mut book = AlarmBook::default();
        book.save(None, 7, 0, String::new(), DAILY, 0);
        book.tick_at(3600, utc);
        assert_eq!(book.next().unwrap().1, SEVEN);
        book.tick_at(3700, |t| LocalDateTime { offset: 3600, ..utc(t + 3600) });
        assert_eq!(book.next().unwrap().1, SEVEN - 3600);
        let gap = |at| if at < 7200 { utc(at) } else { LocalDateTime { offset: 3600, ..utc(at + 3600) } };
        let fold = |at| if at < 7200 { LocalDateTime { offset: 3600, ..utc(at + 3600) } } else { utc(at) };
        assert_eq!(resolve(9000, gap), 7200);
        assert_eq!(resolve(9000, fold), 5400);
        let mut book = AlarmBook::default();
        book.save(None, 2, 30, String::new(), DAILY, 0);
        assert!(book.tick_at(5400, fold));
        book.dismiss(false, 5400);
        assert!(!book.tick_at(9000, fold));
        assert_eq!(book.active(), None);
    }

    #[test]
    fn lowering_the_gate_silences_every_channel_and_resets_the_envelope() {
        let gate = AtomicBool::new(true);
        let mut time = 0.0;
        let mut output = AudioBuffer::new_with_size(512, 2);
        render(&gate, &mut time, 48000.0, &mut output);
        assert!(output.channel(0).iter().any(|&v| v != 0.0));
        assert_eq!(output.channel(0), output.channel(1));
        gate.store(false, Ordering::Relaxed);
        render(&gate, &mut time, 48000.0, &mut output);
        assert!(output.channel(0).iter().chain(output.channel(1)).all(|&v| v == 0.0));
        assert_eq!(time, 0.0);
    }
}
