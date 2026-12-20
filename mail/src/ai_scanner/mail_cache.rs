//! Read-only views of the mail index shared by scanning and bookkeeping.
use super::ScanEnvelope;
use crate::{mail_index::{attachment_refs, list_headers}, source::AttachmentRef};
use makepad_search::{document_terms, fold};
use makepad_sqlite::{Connection, Value as Sql};
use makepad_strict_json::Value as Json;
use std::{path::{Path, PathBuf}, time::Duration};

pub(crate) fn open(path: &Path) -> Option<Connection> {
    path.is_file().then(|| Connection::open_read_only(path, Duration::from_millis(150)).ok()).flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheField {
    /// A word or a phrase anywhere in the message.
    Any,
    From,
    To,
    Subject,
    Filename,
    HasAttachment,
}

/// One word, phrase or `field:value` of a search, folded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CacheTerm {
    field: CacheField,
    value: String,
    negative: bool,
}

impl CacheTerm {
    pub(crate) fn needs_content(&self) -> bool {
        matches!(self.field, CacheField::Any | CacheField::Filename | CacheField::HasAttachment)
    }
}

/// The terms of a search this computer can answer by itself: words,
/// `"quoted phrases"`, `from:`, `to:`, `subject:`, `filename:`,
/// `has:attachment`, each with `-` in front for "not". `None` for a search
/// only Gmail can answer (`OR`, groups, `label:`, `larger:`, `in:` ...):
/// answering half of it would hide the mail the other half finds.
pub(crate) fn parse_cache_query(query: &str) -> Option<Vec<CacheTerm>> {
    // (text, whether it opened with a quote, whether any of it was quoted)
    let mut pieces: Vec<(String, bool, bool)> = Vec::new();
    let (mut current, mut quoted, mut phrase, mut any_quote) = (String::new(), false, false, false);
    for c in query.chars() {
        if c == '"' {
            phrase |= current.is_empty() || current == "-";
            any_quote = true;
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            if !current.is_empty() {
                pieces.push((std::mem::take(&mut current), phrase, any_quote));
            }
            (phrase, any_quote) = (false, false);
        } else {
            current.push(c);
        }
    }
    if quoted {
        return None;
    }
    if !current.is_empty() {
        pieces.push((current, phrase, any_quote));
    }
    let mut terms = Vec::new();
    for (piece, phrase, any_quote) in pieces {
        if !any_quote && (piece == "OR" || piece.contains(['(', ')', '{', '}', '|'])) {
            return None;
        }
        let negative = piece.len() > 1 && piece.starts_with('-');
        let piece = if negative { &piece[1..] } else { piece.as_str() };
        let operator = piece.split_once(':').filter(|(name, _)| !phrase && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_'));
        let (field, value) = match operator {
            None => (CacheField::Any, piece),
            Some((name, value)) => match name.to_ascii_lowercase().as_str() {
                "from" => (CacheField::From, value),
                "to" => (CacheField::To, value),
                "subject" => (CacheField::Subject, value),
                "filename" => (CacheField::Filename, value),
                "has" if value.eq_ignore_ascii_case("attachment") => (CacheField::HasAttachment, value),
                _ => return None,
            },
        };
        let value = fold(value).split_whitespace().collect::<Vec<_>>().join(" ");
        if !value.is_empty() {
            terms.push(CacheTerm { field, value, negative });
        }
    }
    Some(terms)
}

/// One cached message as a search reads it, folded.
pub(crate) struct CachedHeaders {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) subject: String,
    /// The snippet or the preview.
    pub(crate) other: String,
    /// The attachments' file names, one per line.
    pub(crate) filenames: String,
    pub(crate) has_attachment: bool,
}

impl CachedHeaders {
    /// `words`: every word of the whole message, one per line, where the cache keeps them.
    pub(crate) fn matches(&self, terms: &[CacheTerm], words: Option<&str>) -> bool {
        terms.iter().all(|term| {
            let found = match term.field {
                CacheField::From => self.from.contains(&term.value),
                CacheField::To => self.to.contains(&term.value),
                CacheField::Subject => self.subject.contains(&term.value),
                CacheField::Filename => self.filenames.contains(&term.value),
                CacheField::HasAttachment => self.has_attachment,
                CacheField::Any => {
                    [&self.from, &self.to, &self.subject, &self.other, &self.filenames].iter().any(|text| text.contains(&term.value))
                        // The text itself is not read: a phrase counts when each of its words is in the message.
                        || words.is_some_and(|words| {
                            let atoms = document_terms(&[&term.value]);
                            !atoms.is_empty() && atoms.iter().all(|atom| words.contains(atom.as_str()))
                        })
                }
            };
            found != term.negative
        })
    }
}

pub(crate) struct MailCache {
    path: PathBuf,
    source: String,
}

fn envelope(key: &str, meta: &Json) -> ScanEnvelope {
    let text = |key: &str| meta.get(key).and_then(Json::as_str).unwrap_or("").to_owned();
    let strings = |key: &str| meta.get(key).and_then(Json::as_arr).unwrap_or(&[]).iter().filter_map(Json::as_str);
    let mut attachments = attachment_refs(meta);
    if attachments.is_empty() {
        // Old IMAP rows have only filenames. The part order is immutable.
        attachments.extend(strings("attachments").map(|name| AttachmentRef { name: name.into(), ..Default::default() }));
    }
    ScanEnvelope {
        msg_key: key.to_owned(),
        thread_id: text("thread_id"),
        message_id: text("message_id"),
        date_unix: meta.get("date").and_then(Json::as_i64).unwrap_or(0),
        from: text("from"),
        to: text("to"),
        list_headers: list_headers(meta),
        subject: text("subject"),
        snippet: text("preview"),
        label_ids: strings("label_ids").map(str::to_owned).collect(),
        attachments,
        body_fetched: meta.get("body_fetched").and_then(Json::as_bool).unwrap_or(true),
        ..Default::default()
    }
}

impl MailCache {
    pub(crate) fn new(path: PathBuf, source: String) -> Self {
        Self { path, source }
    }

    pub(crate) fn envelope(&self, key: &str, full: bool) -> Option<ScanEnvelope> {
        let mut db = open(&self.path)?;
        let sql = if full {
            "SELECT d.metadata, d.body, p.html FROM mail_documents_v1 d LEFT JOIN mail_presentations_v1 p ON p.id = d.id WHERE d.source = ?1 AND d.item_key = ?2"
        } else {
            "SELECT metadata FROM mail_documents_v1 WHERE source = ?1 AND item_key = ?2"
        };
        let row = db.query(sql, &[Sql::text(&self.source), Sql::text(key)]).ok()?.rows.into_iter().next()?;
        let meta = makepad_strict_json::parse(row.first()?.as_text()?.as_bytes()).ok()?;
        let mut env = envelope(key, &meta);
        if full {
            if !env.body_fetched { return None; }
            env.body_text = row[1].as_text()?.to_owned();
            env.presentation = row[2].as_text().unwrap_or("").to_owned();
        } else {
            env.body_fetched = false;
        }
        Some(env)
    }

    /// The last complete inventory, if the writer has finished one.
    pub(crate) fn cursor(&self) -> Option<String> {
        let mut db = open(&self.path)?;
        let found = db.query("SELECT cursor FROM mail_source_state_v1 WHERE source=?", &[Sql::text(&self.source)]).ok()?;
        Some(found.rows.first()?.first()?.as_text()?.to_owned())
    }

    /// Each statement releases its read lock before matching or taking the
    /// next batch. A listing needs only metadata, never text or HTML.
    pub(crate) fn visit(
        &self, terms: &[CacheTerm], after: Option<i64>, before: Option<i64>,
        stop: impl Fn(usize) -> bool, mut visit: impl FnMut(ScanEnvelope, bool),
    ) -> bool {
        let Some(mut db) = open(&self.path) else { return false };
        let columns = if terms.is_empty() { "id,item_key,metadata" } else { "id,item_key,metadata,terms" };
        let sql = format!("SELECT {columns} FROM mail_documents_v1 WHERE source=?1 AND id>?2 ORDER BY id LIMIT 256");
        let (mut last, mut read) = (0, 0);
        while !stop(read) {
            let Ok(found) = db.query(&sql, &[Sql::text(&self.source), Sql::Integer(last)]) else { return false };
            let count = found.rows.len();
            for row in found.rows {
                read += 1;
                let [Sql::Integer(id), Sql::Text(key), Sql::Text(raw), ..] = &row[..] else { return false };
                if *id <= last { return false; }
                last = *id;
                let Ok(meta) = makepad_strict_json::parse(raw.as_bytes()) else { return false };
                let date = meta.get("date").and_then(Json::as_i64).unwrap_or(0);
                if after.is_some_and(|start| date < start) || before.is_some_and(|end| date >= end) { continue; }
                let env = envelope(key, &meta);
                let matches = terms.is_empty() || CachedHeaders {
                    from: fold(&env.from),
                    to: fold(&env.to),
                    subject: fold(&env.subject),
                    other: fold(&env.snippet),
                    filenames: env.attachments.iter().map(|att| fold(&att.name)).collect::<Vec<_>>().join("\n"),
                    has_attachment: !env.attachments.is_empty() || meta.get("has_attachment").and_then(Json::as_bool).unwrap_or(false),
                }.matches(terms, row.get(3).and_then(Sql::as_text));
                visit(env, matches);
            }
            if count < 256 { return true; }
        }
        false
    }
}
