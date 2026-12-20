//! JSON codec and the pure save-state reducer. No widget types.

use crate::model::*;
use makepad_strict_json::{self as json, Value};
use std::collections::HashMap;

pub fn encode(doc: &NotesDocument) -> Result<Vec<u8>, &'static str> {
    encode_notes(doc, doc.notes.iter(), doc.next_id, doc.revision, MAX_STORAGE_BYTES)
}

/// Keep the ordinary edit path independent of the bytes in untouched notes.
/// Each byte needs at most six JSON bytes. Each fixed-schema object (including
/// the root) adds under 256 bytes even with 20 digits per integer and the ID.
pub(crate) fn validate_change(
    doc: &NotesDocument,
    candidate: &Note,
    next_id: u64,
    revision: u64,
    budget: usize,
) -> Result<(), &'static str> {
    if candidate.source.len() > MAX_SOURCE_BYTES {
        return Err("Note exceeds 32 KiB. Shorten it or export a copy.");
    }
    let bytes = candidate.source.len() + doc.notes.iter()
        .filter(|n| n.id != candidate.id).map(|n| n.source.len()).sum::<usize>();
    if bytes > MAX_AGGREGATE_SOURCE_BYTES {
        return Err("Notes are full. Free space in Recently Deleted.");
    }
    if bytes * 6 + (doc.notes.len() + 2) * 256 > budget {
        // Near the limit use the very same codec as the write, including
        // changes to counters, timestamps and escaped control characters.
        let notes = doc.notes.iter().filter(|n| n.id != candidate.id)
            .chain(std::iter::once(candidate));
        encode_notes(doc, notes, next_id, revision, budget)?;
    }
    Ok(())
}

fn encode_notes<'a>(
    doc: &NotesDocument,
    entries: impl Iterator<Item = &'a Note>,
    next_id: u64,
    revision: u64,
    budget: usize,
) -> Result<Vec<u8>, &'static str> {
    let root = document_value(doc, entries, next_id, revision)?;
    let text = root.to_json();
    if text.len() > budget {
        return Err("encoded document is too large");
    }
    Ok(text.into_bytes())
}

fn document_value<'a>(
    doc: &NotesDocument,
    entries: impl Iterator<Item = &'a Note>,
    next_id: u64,
    revision: u64,
) -> Result<Value, &'static str> {
    let mut notes = Vec::with_capacity(doc.notes.len());
    for note in entries {
        notes.push(json::obj(vec![
            ("id", json::s(note.id.wire())),
            ("folder", json::s(note.folder.as_str())),
            ("source", json::s(&note.source)),
            ("pinned", Value::Bool(note.pinned)),
            ("created_ms", Value::Int(note.created_ms)),
            ("edited_ms", Value::Int(note.edited_ms)),
            (
                "deleted_ms",
                match note.deleted_ms {
                    Some(ms) => Value::Int(ms),
                    None => Value::Null,
                },
            ),
        ]));
    }
    Ok(json::obj(vec![
        ("version", Value::Int(doc.version as i64)),
        ("seed_version", Value::Int(doc.seed_version as i64)),
        ("seed_anchor_ms", Value::Int(doc.seed_anchor_ms)),
        ("next_id", Value::Int(i64::try_from(next_id).map_err(|_| "next_id out of range")?)),
        ("revision", Value::Int(i64::try_from(revision).map_err(|_| "revision out of range")?)),
        ("notes", Value::Arr(notes)),
    ]))
}

fn req_i64(obj: &Value, key: &str) -> Result<i64, &'static str> {
    obj.get(key).and_then(Value::as_i64).ok_or("missing or invalid integer field")
}

fn req_u64(obj: &Value, key: &str) -> Result<u64, &'static str> {
    let n = req_i64(obj, key)?;
    if n < 0 {
        return Err("integer field is negative");
    }
    Ok(n as u64)
}

fn req_str<'a>(obj: &'a Value, key: &str) -> Result<&'a str, &'static str> {
    obj.get(key).and_then(Value::as_str).ok_or("missing or invalid string field")
}

fn req_bool(obj: &Value, key: &str) -> Result<bool, &'static str> {
    obj.get(key).and_then(Value::as_bool).ok_or("missing or invalid boolean field")
}

fn decode_note(value: &Value) -> Result<Note, &'static str> {
    let id = NoteId::parse(req_str(value, "id")?).ok_or("invalid note id")?;
    let folder = FolderId::parse(req_str(value, "folder")?).ok_or("invalid folder")?;
    let source = req_str(value, "source")?.to_string();
    if source.len() > MAX_SOURCE_BYTES {
        return Err("note source too large");
    }
    let pinned = req_bool(value, "pinned")?;
    let created_ms = req_i64(value, "created_ms")?;
    let edited_ms = req_i64(value, "edited_ms")?;
    if edited_ms < created_ms {
        return Err("edited before created");
    }
    let deleted_ms = match value.get("deleted_ms") {
        None | Some(Value::Null) => None,
        Some(Value::Int(ms)) => {
            if *ms < created_ms {
                return Err("deleted before created");
            }
            Some(*ms)
        }
        _ => return Err("invalid deleted_ms"),
    };
    Ok(Note {
        id,
        folder,
        source,
        pinned,
        created_ms,
        edited_ms,
        deleted_ms,
    })
}

pub fn decode(bytes: &[u8]) -> Result<NotesDocument, &'static str> {
    if bytes.len() > MAX_STORAGE_BYTES {
        return Err("stored document is too large");
    }
    let value = json::parse(bytes).map_err(|_| "malformed json")?;
    let version = req_i64(&value, "version")?;
    if version != DOCUMENT_VERSION as i64 {
        return Err("unsupported version");
    }
    let seed_version = u32::try_from(req_u64(&value, "seed_version")?)
        .map_err(|_| "seed version out of range")?;
    let seed_anchor_ms = req_i64(&value, "seed_anchor_ms")?;
    let next_id = req_u64(&value, "next_id")?;
    let revision = req_u64(&value, "revision")?;
    let notes_v = value.get("notes").and_then(Value::as_arr).ok_or("missing notes array")?;
    if notes_v.len() > MAX_NOTES {
        return Err("too many notes");
    }
    let mut notes = Vec::with_capacity(notes_v.len());
    let mut seen = std::collections::HashSet::new();
    let mut aggregate = 0usize;
    for item in notes_v {
        let note = decode_note(item)?;
        if !seen.insert(note.id) {
            return Err("duplicate note id");
        }
        if note.id.0 >= next_id {
            return Err("note id meets or exceeds next_id");
        }
        aggregate = aggregate.saturating_add(note.source.len());
        if aggregate > MAX_AGGREGATE_SOURCE_BYTES {
            return Err("aggregate source too large");
        }
        notes.push(note);
    }
    Ok(NotesDocument {
        version: DOCUMENT_VERSION,
        seed_version,
        seed_anchor_ms,
        next_id,
        revision,
        notes,
    })
}

pub(crate) const RECOVERY_KEY: &str = "notes-recovery.json";

pub(crate) struct Draft {
    pub note: Note,
    pub error: String,
}

pub(crate) struct Recovery {
    pub doc: NotesDocument,
    pub drafts: HashMap<NoteId, Draft>,
}

/// Written under a separate key when shutdown leaves no event loop to
/// deliver the previous write's acknowledgement. A rejected draft never
/// enters the accepted document, even on restore.
pub(crate) fn checkpoint(
    doc: &NotesDocument,
    drafts: &HashMap<NoteId, Draft>,
) -> Result<Vec<u8>, &'static str> {
    let drafts = drafts.values().map(|d| json::obj(vec![
        ("id", json::s(d.note.id.wire())),
        ("source", json::s(&d.note.source)),
    ])).collect();
    Ok(json::obj(vec![
        ("document", document_value(doc, doc.notes.iter(), doc.next_id, doc.revision)?),
        ("drafts", Value::Arr(drafts)),
    ]).to_json().into_bytes())
}

pub(crate) fn recover(bytes: &[u8]) -> Result<Recovery, &'static str> {
    let root = json::parse(bytes).map_err(|_| "Unreadable recovery data")?;
    let doc = decode(root.get("document").ok_or("Missing recovery document")?.to_json().as_bytes())?;
    let mut drafts = HashMap::new();
    for item in root.get("drafts").and_then(Value::as_arr).ok_or("Missing recovery drafts")? {
        let id = NoteId::parse(req_str(item, "id")?).ok_or("Invalid draft ID")?;
        let mut note = doc.note(id).filter(|n| !n.is_deleted()).ok_or("Missing draft note")?.clone();
        note.source = req_str(item, "source")?.into();
        let draft = Draft { note, error: "Unsaved draft recovered. Edit it or export a copy.".into() };
        if drafts.insert(id, draft).is_some() { return Err("Duplicate recovery draft"); }
    }
    Ok(Recovery { doc, drafts })
}

pub enum LoadOutcome {
    Missing,
    Loaded(NotesDocument),
    Error { message: &'static str },
}

pub fn load_from_storage(bytes: Option<&[u8]>) -> LoadOutcome {
    match bytes {
        None => LoadOutcome::Missing,
        Some(bytes) => match decode(bytes) {
            Ok(doc) => LoadOutcome::Loaded(doc),
            Err(message) => LoadOutcome::Error { message },
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CloseState {
    #[default]
    Open,
    Waiting,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveMachine {
    pub current: u64,
    pub saved: u64,
    pub in_flight: Option<(u64, u64)>,
    pub error: Option<String>,
    pub debounce_deadline_ms: Option<i64>,
    pub close: CloseState,
}

impl SaveMachine {
    pub fn is_saved(&self) -> bool {
        self.current == self.saved && self.in_flight.is_none() && self.error.is_none()
    }

    pub fn may_close(&self) -> bool {
        self.close == CloseState::Waiting && self.is_saved()
    }

    pub fn failed(&mut self, message: String) {
        self.error = Some(message);
        self.debounce_deadline_ms = None;
        if self.close == CloseState::Waiting {
            self.close = CloseState::Failed;
        }
    }

    pub fn remaining_ms(&self, elapsed_ms: i64) -> Option<i64> {
        self.debounce_deadline_ms.map(|deadline| deadline.saturating_sub(elapsed_ms).max(1))
    }

    pub fn status_label(&self, load: LoadState) -> &'static str {
        match load {
            LoadState::Loading => "",
            LoadState::Error => "Couldn't load",
            LoadState::Ready => {
                if self.error.is_some() {
                    "Couldn't save"
                } else if self.is_saved() {
                    "Saved"
                } else {
                    "Saving"
                }
            }
        }
    }
}

pub enum SaveEvent {
    Changed { revision: u64, now_ms: i64, debounce: bool },
    Timer { now_ms: i64 },
    Ack { request_id: u64, ok: bool, message: String },
    Flush,
    Close,
    CancelClose,
    Retry,
}

pub enum SaveEffect {
    None,
    Write { revision: u64 },
}

pub fn reduce_save(machine: &mut SaveMachine, event: SaveEvent) -> SaveEffect {
    match event {
        SaveEvent::Changed { revision, now_ms, debounce } => {
            machine.current = revision;
            machine.error = None;
            if machine.close == CloseState::Failed {
                machine.close = CloseState::Open;
            }
            if debounce && machine.close == CloseState::Open {
                machine.debounce_deadline_ms = Some(now_ms.saturating_add(SAVE_DEBOUNCE_MS));
                SaveEffect::None
            } else {
                machine.debounce_deadline_ms = None;
                start_write_if_idle(machine)
            }
        }
        SaveEvent::Timer { now_ms } => {
            if let Some(deadline) = machine.debounce_deadline_ms {
                if now_ms >= deadline {
                    machine.debounce_deadline_ms = None;
                    return start_write_if_idle(machine);
                }
            }
            SaveEffect::None
        }
        SaveEvent::Ack { request_id, ok, message } => {
            let Some((rid, rev)) = machine.in_flight else {
                return SaveEffect::None;
            };
            if rid != request_id {
                return SaveEffect::None;
            }
            machine.in_flight = None;
            if ok {
                machine.saved = rev;
                machine.error = None;
                if machine.current > machine.saved {
                    start_write_if_idle(machine)
                } else {
                    SaveEffect::None
                }
            } else {
                machine.failed(message);
                SaveEffect::None
            }
        }
        SaveEvent::CancelClose => {
            machine.close = CloseState::Open;
            SaveEffect::None
        }
        SaveEvent::Close => {
            machine.close = if machine.error.is_some() { CloseState::Failed } else { CloseState::Waiting };
            reduce_save(machine, SaveEvent::Flush)
        }
        SaveEvent::Flush => {
            machine.debounce_deadline_ms = None;
            if machine.error.is_some() { SaveEffect::None } else { start_write_if_idle(machine) }
        }
        SaveEvent::Retry => {
            if machine.close == CloseState::Failed {
                machine.close = CloseState::Waiting;
            }
            machine.error = None;
            machine.debounce_deadline_ms = None;
            start_write_if_idle(machine)
        }
    }
}

fn start_write_if_idle(machine: &mut SaveMachine) -> SaveEffect {
    if machine.in_flight.is_some() {
        return SaveEffect::None;
    }
    if machine.current == machine.saved && machine.error.is_none() {
        return SaveEffect::None;
    }
    machine.debounce_deadline_ms = None;
    SaveEffect::Write { revision: machine.current }
}

pub fn record_write(machine: &mut SaveMachine, request_id: u64, revision: u64) {
    machine.in_flight = Some((request_id, revision));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed;

    #[test]
    fn json_round_trip_and_rejects() {
        let doc = seed::generate(1_788_955_200_000);
        let bytes = encode(&doc).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains("\\n"));
        let back = decode(&bytes).unwrap();
        assert_eq!(back.notes.len(), doc.notes.len());
        assert_eq!(back.notes[0].source, doc.notes[0].source);
        assert_eq!(back.next_id, 21);
        assert!(decode(b"not json").is_err());
        assert!(decode(br#"{"version":1,"seed_version":1,"seed_anchor_ms":0,"next_id":1,"revision":0,"notes":[{"id":"n000001","folder":"notes","source":"","pinned":false,"created_ms":0,"edited_ms":0,"deleted_ms":null},{"id":"n000001","folder":"notes","source":"","pinned":false,"created_ms":0,"edited_ms":0,"deleted_ms":null}]}"#).is_err());
        assert!(decode(br#"{"version":1,"seed_version":1,"seed_anchor_ms":0,"next_id":1,"revision":0,"notes":[],"notes":[]}"#).is_err());
        assert!(decode(br#"{"version":1,"seed_version":1,"seed_anchor_ms":0,"next_id":1,"revision":0,"notes":[{"id":"n000001","folder":"inbox","source":"","pinned":false,"created_ms":0,"edited_ms":0,"deleted_ms":null}]}"#).is_err());
        assert!(decode(br#"{"version":2,"seed_version":1,"seed_anchor_ms":0,"next_id":1,"revision":0,"notes":[]}"#).is_err());
        assert!(decode(br#"{"version":1,"seed_version":1,"seed_anchor_ms":0,"next_id":1,"revision":0,"notes":[{"id":"n000001","folder":"notes","source":"","pinned":false,"created_ms":10,"edited_ms":0,"deleted_ms":null}]}"#).is_err());
        match load_from_storage(None) {
            LoadOutcome::Missing => {}
            _ => panic!("missing storage must seed"),
        }
        let empty = NotesDocument::empty(0);
        let empty_bytes = encode(&empty).unwrap();
        match load_from_storage(Some(&empty_bytes)) {
            LoadOutcome::Loaded(doc) => assert!(doc.notes.is_empty()),
            _ => panic!("valid empty must load"),
        }
        match load_from_storage(Some(b"{")) {
            LoadOutcome::Error { .. } => {}
            _ => panic!("corruption must not seed"),
        }
    }

    #[test]
    fn recovery_restores_unaccepted_input_separately() {
        let doc = seed::generate(100);
        let mut note = doc.notes[0].clone();
        note.source = "Draft 😀".into();
        let id = note.id;
        let drafts = HashMap::from([(id, Draft { note, error: "test".into() })]);
        let recovery = recover(&checkpoint(&doc, &drafts).unwrap()).unwrap();
        assert_eq!(recovery.doc, doc);
        assert_eq!(recovery.drafts[&id].note.source, "Draft 😀");
        assert!(recover(b"{}").is_err());
    }

    #[test]
    fn exact_encoded_budget_includes_escapes_and_metadata() {
        let doc = seed::generate(100);
        let mut candidate = doc.notes[0].clone();
        let size = encode(&doc).unwrap().len();
        let validate = |note: &Note| validate_change(&doc, note, doc.next_id, doc.revision, size);
        assert!(validate(&candidate).is_ok());
        candidate.source = "\"".repeat(candidate.source.len());
        assert_eq!(validate(&candidate), Err("encoded document is too large"));
        let empty = String::from_utf8(encode(&NotesDocument::empty(0)).unwrap()).unwrap();
        let invalid = empty.replace("\"seed_version\":1", "\"seed_version\":4294967296");
        assert_eq!(decode(invalid.as_bytes()), Err("seed version out of range"));
    }

    #[test]
    fn close_flushes_through_final_ack_and_can_cancel_or_retry() {
        let mut m = SaveMachine::default();
        reduce_save(&mut m, SaveEvent::Changed { revision: 1, now_ms: 10, debounce: true });
        assert!(matches!(reduce_save(&mut m, SaveEvent::Close), SaveEffect::Write { revision: 1 }));
        assert_eq!(m.remaining_ms(11), None);
        record_write(&mut m, 10, 1);
        reduce_save(&mut m, SaveEvent::Changed { revision: 2, now_ms: 12, debounce: true });
        let ack = |request_id, ok| SaveEvent::Ack { request_id, ok, message: "io".into() };
        assert!(matches!(reduce_save(&mut m, ack(10, true)), SaveEffect::Write { revision: 2 }));
        assert!(!m.may_close());
        record_write(&mut m, 11, 2);
        reduce_save(&mut m, ack(10, true));
        assert!(!m.may_close());
        reduce_save(&mut m, ack(11, false));
        assert_eq!(m.close, CloseState::Failed);
        let mut cancelled = m.clone();
        reduce_save(&mut cancelled, SaveEvent::CancelClose);
        reduce_save(&mut cancelled, SaveEvent::Changed { revision: 3, now_ms: 15, debounce: false });
        record_write(&mut cancelled, 13, 3);
        reduce_save(&mut cancelled, ack(13, true));
        assert!(!cancelled.may_close());
        assert!(matches!(reduce_save(&mut m, SaveEvent::Retry), SaveEffect::Write { revision: 2 }));
        record_write(&mut m, 12, 2);
        reduce_save(&mut m, ack(12, true));
        assert!(m.may_close());
    }

    #[test]
    fn save_reducer_debounce_coalesce_and_false_saved() {
        let mut m = SaveMachine::default();
        assert!(matches!(
            reduce_save(&mut m, SaveEvent::Changed { revision: 1, now_ms: 0, debounce: true }),
            SaveEffect::None
        ));
        assert!(!m.is_saved());
        assert!(matches!(
            reduce_save(&mut m, SaveEvent::Timer { now_ms: 100 }),
            SaveEffect::None
        ));
        assert_eq!(m.remaining_ms(100), Some(200));
        assert!(matches!(
            reduce_save(&mut m, SaveEvent::Timer { now_ms: 300 }),
            SaveEffect::Write { revision: 1 }
        ));
        record_write(&mut m, 10, 1);
        assert!(matches!(
            reduce_save(&mut m, SaveEvent::Changed { revision: 2, now_ms: 400, debounce: true }),
            SaveEffect::None
        ));
        assert!(m.in_flight.is_some());
        let effect = reduce_save(
            &mut m,
            SaveEvent::Ack { request_id: 10, ok: true, message: String::new() },
        );
        assert!(matches!(effect, SaveEffect::Write { revision: 2 }));
        assert_eq!(m.saved, 1);
        assert!(!m.is_saved());
        record_write(&mut m, 11, 2);
        reduce_save(
            &mut m,
            SaveEvent::Ack { request_id: 11, ok: false, message: "io".into() },
        );
        assert_eq!(m.error.as_deref(), Some("io"));
        assert!(!m.is_saved());
        assert_eq!(m.status_label(LoadState::Ready), "Couldn't save");
        let effect = reduce_save(&mut m, SaveEvent::Retry);
        assert!(matches!(effect, SaveEffect::Write { revision: 2 }));
        record_write(&mut m, 12, 2);
        reduce_save(
            &mut m,
            SaveEvent::Ack { request_id: 12, ok: true, message: String::new() },
        );
        assert!(m.is_saved());
        assert_eq!(m.status_label(LoadState::Ready), "Saved");
        // Immediate change while idle writes now.
        let effect = reduce_save(
            &mut m,
            SaveEvent::Changed { revision: 3, now_ms: 1000, debounce: false },
        );
        assert!(matches!(effect, SaveEffect::Write { revision: 3 }));
    }
}
