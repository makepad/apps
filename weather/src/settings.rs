//! One storage value per revision. A late read restores the baseline first,
//! then replays choices by city identity and the unit the user actually saw.
use crate::model::{city_catalogue, parse_cities, City, CityId, TempUnit, WeatherState, MAX_CITIES};
use makepad_widgets::makepad_platform::storage::{StorageHandle, StorageRequestId, StorageResponse, StorageResult};
use makepad_widgets::Cx;
use std::fmt::Write;

const KEYS: [&str; 4] = ["settings", "cities", "city", "unit"];

fn encode(state: &WeatherState) -> Vec<u8> {
    let CityId(lat, lon) = state.city().id();
    let mut text = format!("weather-v1\t{lat},{lon}\t{}\n", state.unit.storage_byte() as char);
    for city in &state.cities {
        let CityId(lat, lon) = city.id();
        writeln!(text, "{lat},{lon}").unwrap();
    }
    text.into_bytes()
}

fn decode(bytes: &[u8]) -> Option<WeatherState> {
    let parse_id = |s: &str| {
        let (lat, lon) = s.split_once(',')?;
        Some(CityId(lat.parse().ok()?, lon.parse().ok()?))
    };
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    let mut header = lines.next()?.strip_prefix("weather-v1\t")?.split('\t');
    let selected_city_id = parse_id(header.next()?)?;
    let unit = TempUnit::from_storage(header.next()?.as_bytes())?;
    if header.next().is_some() {
        return None;
    }
    let mut cities = Vec::new();
    for row in lines {
        let id = parse_id(row)?;
        let city = city_catalogue().iter().find(|c| c.id() == id)?;
        if cities.contains(city) || cities.len() >= MAX_CITIES {
            return None;
        }
        cities.push(*city);
    }
    let city = cities.iter().position(|c| c.id() == selected_city_id)?;
    Some(WeatherState { cities, city, unit })
}

#[derive(Default)]
struct Restore {
    pending: [Option<StorageRequestId>; 4],
    values: [Option<Vec<u8>>; 4],
    failed: [bool; 4],
}

impl Restore {
    fn baseline(&self) -> Option<(WeatherState, bool)> {
        let [snapshot, cities, index, unit] = &self.values;
        if let Some(bytes) = snapshot {
            return Some((decode(bytes)?, false));
        }
        if self.failed.contains(&true) {
            return None;
        }
        let mut state = WeatherState::default();
        if let Some(bytes) = cities {
            state.cities = parse_cities(bytes);
            if state.cities.is_empty() {
                return None;
            }
        }
        if let Some(bytes) = index {
            let city = std::str::from_utf8(bytes).ok()?.trim().parse().ok()?;
            state.select_city(city);
        }
        if let Some(bytes) = unit {
            state.unit = TempUnit::from_storage(bytes)?;
        }
        Some((state, self.values.iter().any(Option::is_some)))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Edit {
    Select(City),
    Remove(CityId),
    Unit(TempUnit),
}

impl Edit {
    fn apply(self, state: &mut WeatherState) -> bool {
        match self {
            Edit::Select(city) => {
                let Some(i) = state.add_city(city) else { return false };
                state.city = i;
            }
            Edit::Remove(id) => {
                if let Some(i) = state.cities.iter().position(|c| c.id() == id) {
                    if state.cities.len() == 1 {
                        return false;
                    }
                    state.cities.remove(i);
                    if i < state.city {
                        state.city -= 1;
                    } else {
                        state.city = state.city.min(state.cities.len() - 1);
                    }
                }
            }
            Edit::Unit(unit) => state.unit = unit,
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Notice {
    LoadFailed,
    SaveFailed,
    Conflict,
}

impl Notice {
    pub fn label(self) -> &'static str {
        match self {
            Self::LoadFailed => "Load failed · Retry",
            Self::SaveFailed => "Save failed · Retry",
            Self::Conflict => "List changed · Review",
        }
    }
}

#[derive(Default)]
pub(crate) struct Settings {
    pub state: WeatherState,
    pub notice: Option<Notice>,
    restore: Option<Restore>,
    edits: Vec<Edit>,
    dirty: bool,
    writing: Option<StorageRequestId>,
}

impl Settings {
    pub fn load(&mut self, cx: &mut Cx, storage: &StorageHandle) {
        self.notice = None;
        self.restore = Some(Restore {
            pending: KEYS.map(|key| Some(storage.get(cx, key))),
            ..Restore::default()
        });
    }

    pub fn edit(&mut self, edit: Edit) -> bool {
        if !edit.apply(&mut self.state) {
            return false;
        }
        if self.restore.is_some() {
            self.edits.push(edit);
        }
        self.dirty = true;
        true
    }

    fn can_save(&self) -> bool {
        self.dirty && self.restore.is_none() && self.writing.is_none() && self.notice != Some(Notice::SaveFailed)
    }

    pub fn save(&mut self, cx: &mut Cx, storage: &StorageHandle) {
        if self.can_save() {
            self.writing = Some(storage.set(cx, KEYS[0], encode(&self.state)));
            self.dirty = false;
        }
    }

    /// Keep a failed baseline protected, including edits made before Retry.
    /// Only a complete, validated restore enables writes.
    pub fn receive(&mut self, response: &StorageResponse) -> bool {
        if self.writing == Some(response.request_id) {
            self.writing = None;
            if !matches!(response.result, Ok(StorageResult::Unit)) {
                self.dirty = true;
                self.notice = Some(Notice::SaveFailed);
            }
            return true;
        }
        let Some(restore) = self.restore.as_mut() else { return false };
        let Some(i) = restore.pending.iter().position(|id| *id == Some(response.request_id)) else { return false };
        restore.pending[i] = None;
        match &response.result {
            Ok(StorageResult::Value(value)) => restore.values[i] = value.clone(),
            _ => restore.failed[i] = true,
        }
        if restore.pending.iter().any(Option::is_some) {
            return false;
        }
        let Some((mut baseline, migrate)) = restore.baseline() else {
            self.notice = Some(Notice::LoadFailed);
            return true;
        };
        self.restore = None;
        for edit in self.edits.drain(..) {
            if !edit.apply(&mut baseline) {
                self.notice = Some(Notice::Conflict);
            }
        }
        self.state = baseline;
        self.dirty |= migrate;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::serialize_cities;
    use makepad_widgets::makepad_platform::storage::{StorageError, StorageOp};

    fn loading() -> Settings {
        Settings {
            restore: Some(Restore {
                pending: [1, 2, 3, 4].map(|id| Some(StorageRequestId(id))),
                ..Restore::default()
            }),
            ..Settings::default()
        }
    }

    fn reply(id: u64, value: Option<Vec<u8>>) -> StorageResponse {
        StorageResponse {
            request_id: StorageRequestId(id),
            namespace: "weather".into(),
            op: StorageOp::Get,
            result: Ok(StorageResult::Value(value)),
        }
    }

    #[test]
    fn reversed_legacy_reads_never_publish_a_partial_list_or_erase_a_toggle() {
        let cities = &city_catalogue()[..6];
        let mut settings = loading();
        assert!(!settings.receive(&reply(3, Some(b"5".to_vec()))));
        assert_eq!(settings.state.city, 0);
        assert!(settings.edit(Edit::Unit(settings.state.unit.toggle())));
        assert!(!settings.receive(&reply(4, Some(b"C".to_vec()))));
        assert!(!settings.receive(&reply(1, None)));
        assert!(!settings.can_save());
        assert!(settings.receive(&reply(2, Some(serialize_cities(cities)))));
        assert!(settings.can_save());
        let next = decode(&encode(&settings.state)).unwrap();
        assert_eq!(next.unit, TempUnit::Fahrenheit);
        assert_eq!(next.cities, cities);
        assert_eq!(next.city(), &cities[5]);
    }

    #[test]
    fn stable_selection_survives_reorder_removal_and_late_legacy_replies() {
        let cities = city_catalogue();
        let mut settings = loading();
        assert!(settings.edit(Edit::Select(cities[4])));
        let mut baseline = WeatherState::default();
        baseline.cities.reverse();
        assert!(!settings.receive(&reply(1, Some(encode(&baseline)))));
        assert!(!settings.receive(&reply(2, Some(b"corrupt".to_vec()))));
        assert!(!settings.receive(&reply(3, Some(b"0".to_vec()))));
        assert!(settings.receive(&reply(4, None)));
        assert_eq!(settings.state.city(), &cities[4]);
        assert!(settings.edit(Edit::Remove(cities[1].id())));
        assert_eq!(settings.state.city(), &cities[4]);
        assert_eq!(settings.state.city, 3);
        assert_eq!(settings.state.cities[0], cities[3]);
        for city in &cities[5..=MAX_CITIES] {
            assert!(settings.edit(Edit::Select(*city)));
        }
        assert!(!settings.edit(Edit::Select(cities[MAX_CITIES + 1])));
        assert!(settings.edit(Edit::Select(cities[4])));
        assert_eq!(settings.state.cities.len(), MAX_CITIES);
    }

    #[test]
    fn corrupt_snapshots_stay_protected_and_failed_saves_keep_the_latest_revision() {
        let mut settings = loading();
        assert!(settings.edit(Edit::Unit(TempUnit::Fahrenheit)));
        for i in 2..=4 {
            settings.receive(&reply(i, None));
        }
        assert!(settings.receive(&reply(1, Some(b"weather-v2".to_vec()))));
        assert_eq!(settings.notice, Some(Notice::LoadFailed));
        assert!(!settings.can_save());
        settings.restore = loading().restore;
        settings.notice = None;
        for i in 1..=4 {
            settings.receive(&reply(i, None));
        }
        assert_eq!(settings.state.unit, TempUnit::Fahrenheit);
        assert!(settings.can_save());
        settings.writing = Some(StorageRequestId(5));
        settings.dirty = false;
        assert!(settings.edit(Edit::Select(city_catalogue()[2])));
        assert!(!settings.can_save());
        assert!(!settings.receive(&reply(4, None)));
        let failure = StorageResponse { op: StorageOp::Set, result: Err(StorageError::Io("write".into())), ..reply(5, None) };
        assert!(settings.receive(&failure));
        assert_eq!(settings.notice.take(), Some(Notice::SaveFailed));
        assert!(settings.can_save());
        assert_eq!(decode(&encode(&settings.state)).unwrap().city, 2);
    }
}
