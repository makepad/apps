//! Durable normalized messages and shared term postings, owned by a worker.
use crate::source::{AttachmentRef, InlinePart, LabelDelta, MailListHeaders, MailMessage};
use makepad_search::{document_terms, fold, TextIndex};
use makepad_sqlite::{Connection, Value as Sql};
use makepad_strict_json::{obj, parse, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default)]
pub struct MessageSummary {
    /// SQLite row ids are local to one cache. The address comes from its
    /// source, never the message headers or a second copy in metadata.
    pub account: Option<Arc<str>>,
    pub id: u64,
    pub message_id: String,
    pub subject: String,
    pub from: String,
    pub to: String,
    /// `Cc`, `Reply-To` and `References` on their own; empty in rows cached
    /// before they were kept.
    pub cc: String,
    pub reply_to: String,
    pub references: String,
    pub date: i64,
    pub mailboxes: Vec<String>,
    /// Further " / "-joined mailbox paths this message belongs to.
    pub labels: Vec<String>,
    pub attachments: Vec<String>,
    pub has_attachment: bool,
    pub preview: String,
    pub incomplete: bool,
    /// The provider's conversation id; empty when it has none.
    pub thread_id: String,
    /// The provider's raw label ids.
    pub label_ids: Vec<String>,
    pub unread: bool,
    pub starred: bool,
    /// False while only list metadata and a snippet are cached.
    pub body_fetched: bool,
    /// One per attachment, for a source that fetches them by reference.
    pub attachment_refs: Vec<AttachmentRef>,
    pub list_headers: Option<Box<MailListHeaders>>,
}

impl MessageSummary {
    fn unread_inbox(&self) -> bool {
        self.unread && self.label_ids.iter().any(|label| label == "INBOX")
    }
}

/// The role of a mailbox by its name, for the smart folders and icons. Gmail
/// names its label mailboxes in the account's language.
pub fn mailbox_kind(name: &str) -> Option<&'static str> {
    let name = name.trim().to_lowercase();
    Some(match name.as_str() {
        "inbox" | "postvak in" | "posteingang" | "boîte de réception" | "bandeja de entrada" => "inbox",
        "sent" | "sent mail" | "sent messages" | "sent items" | "verzonden" | "verzonden berichten"
        | "verzonden items" | "gesendet" | "gesendete objekte" | "messages envoyés" | "envoyés"
        | "enviados" | "elementos enviados" => "sent",
        "drafts" | "draft" | "concepten" | "entwürfe" | "brouillons" | "borradores" => "draft",
        "trash" | "deleted messages" | "deleted items" | "bin" | "prullenbak"
        | "verwijderde berichten" | "papierkorb" | "corbeille" | "papelera" => "trash",
        "spam" | "junk" | "junk mail" | "junk e-mail" | "ongewenste e-mail" => "spam",
        "archive" | "all mail" | "alle e-mail" | "archief" | "alle nachrichten"
        | "tous les messages" => "archive",
        "starred" | "flagged" | "met ster" | "markiert" | "suivis" | "destacados" => "starred",
        "important" | "belangrijk" | "wichtig" | "importants" | "importantes" => "important",
        _ => return None,
    })
}
pub const MAILBOX_KINDS: [&str; 8] =
    ["inbox", "sent", "draft", "trash", "spam", "archive", "starred", "important"];
#[derive(Clone, Debug)]
pub struct MailboxSummary {
    pub path: Vec<String>,
    pub count: usize,
}
#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    /// The matches in result order. Shared with the index's records, so a
    /// page of every match in a large mailbox copies pointers, not strings.
    pub hits: Vec<Arc<MessageSummary>>,
    pub total: usize,
    pub unread: usize,
    pub inbox_unread: usize,
    pub active_indexed: usize,
    pub indexed: usize,
    pub elapsed_ms: f64,
    pub mailboxes: std::sync::Arc<Vec<MailboxSummary>>,
}
pub struct PreparedMessage {
    summary: MessageSummary,
    body: String,
    presentation: String,
    /// Once the whole message is known: what the reader's HTML view shows.
    rich: Option<Arc<RichBody>>,
    terms: Vec<String>,
    json: String,
    terms_text: String,
}
/// A message as sent, for the reader's static HTML view: its HTML (empty for plain-text
/// mail) and the pictures that HTML shows by `cid:`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichBody {
    pub html: String,
    pub inline_parts: Vec<InlinePart>,
}
impl RichBody {
    fn size(&self) -> usize {
        self.html.len() + self.inline_parts.iter().map(|part| part.content_id.len() + part.bytes.len()).sum::<usize>()
    }
}
/// The pictures of a cached rich body, each as its id and its bytes, each length first (u32,
/// little-endian).
fn encode_parts(parts: &[InlinePart]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        for field in [part.content_id.as_bytes(), &part.bytes] {
            out.extend_from_slice(&(field.len() as u32).to_le_bytes());
            out.extend_from_slice(field);
        }
    }
    out
}
fn decode_parts(mut blob: &[u8]) -> Vec<InlinePart> {
    fn field(blob: &mut &[u8]) -> Option<Vec<u8>> {
        let len = u32::from_le_bytes(blob.get(..4)?.try_into().ok()?) as usize;
        let bytes = blob.get(4..4 + len)?.to_vec();
        *blob = &blob[4 + len..];
        Some(bytes)
    }
    let mut parts = Vec::new();
    while let (Some(id), Some(bytes)) = (field(&mut blob), field(&mut blob)) {
        parts.push(InlinePart { content_id: String::from_utf8_lossy(&id).into_owned(), bytes });
    }
    parts
}
impl PreparedMessage {
    pub fn new(message: MailMessage) -> Self {
        let attachments = message.attachments.join(" ");
        let terms = document_terms(&[
            &message.subject,
            &message.from,
            &message.to,
            &message.body,
            &attachments,
        ]);
        let preview = message
            .body
            .split_whitespace()
            .take(50)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(240)
            .collect::<String>();
        let summary = MessageSummary {
            id: 0,
            account: None,
            message_id: message.message_id,
            subject: message.subject,
            from: message.from,
            to: message.to,
            cc: message.cc,
            reply_to: message.reply_to,
            references: message.references,
            date: message.date,
            mailboxes: message.mailboxes,
            labels: message.labels,
            has_attachment: message.has_attachment || !message.attachments.is_empty(),
            attachments: message.attachments,
            preview,
            incomplete: message.incomplete,
            thread_id: message.thread_id,
            label_ids: message.label_ids,
            unread: message.unread,
            starred: message.starred,
            body_fetched: message.body_fetched,
            attachment_refs: message.attachment_refs,
            list_headers: (message.list_headers != MailListHeaders::default()).then(|| Box::new(message.list_headers)),
        };
        let json = summary_json(&summary);
        let terms_text = terms.join("\n");
        let rich = message.body_fetched.then(|| Arc::new(RichBody { html: message.html, inline_parts: message.inline_parts }));
        Self { summary, body: message.body, presentation: message.presentation, rich, terms, json, terms_text }
    }
    /// What a cache hit would show, available before the write. Share large
    /// inline images with the reader while the cache encodes them.
    pub(crate) fn reader_body(&self) -> (String, Option<Arc<RichBody>>) {
        let text = if self.presentation.is_empty() {
            crate::presentation::preview(&crate::presentation::plain(&self.body))
        } else {
            crate::presentation::preview(&self.presentation)
        };
        (text, self.rich.as_ref().filter(|rich| !rich.html.is_empty()).cloned())
    }
    /// Content reads can finish after a label change from history or the UI.
    pub(crate) fn keep_labels(&mut self, row: &MessageSummary) {
        self.summary.mailboxes.clone_from(&row.mailboxes);
        self.summary.labels.clone_from(&row.labels);
        self.summary.label_ids.clone_from(&row.label_ids);
        self.summary.unread = row.unread;
        self.summary.starred = row.starred;
        self.json = summary_json(&self.summary);
    }
    /// The start of the text, as the message list shows it.
    pub fn preview(&self) -> &str {
        &self.summary.preview
    }
    pub fn staging_bytes(&self) -> usize {
        self.body.len() + self.presentation.len() + self.rich.as_deref().map_or(0, RichBody::size) + self.json.len() * 2
            + self.terms_text.len() * 2 + self.terms.len() * std::mem::size_of::<String>()
    }
}
/// The cached metadata of one message.
fn summary_json(summary: &MessageSummary) -> String {
    let list = |items: &[String]| Value::Arr(items.iter().cloned().map(Value::Str).collect());
    let mut fields = vec![
        ("message_id", Value::Str(summary.message_id.clone())),
        ("subject", Value::Str(summary.subject.clone())),
        ("from", Value::Str(summary.from.clone())),
        ("to", Value::Str(summary.to.clone())),
        ("cc", Value::Str(summary.cc.clone())),
        ("reply_to", Value::Str(summary.reply_to.clone())),
        ("references", Value::Str(summary.references.clone())),
        ("date", Value::Int(summary.date)),
        ("mailboxes", list(&summary.mailboxes)),
        ("labels", list(&summary.labels)),
        ("attachments", list(&summary.attachments)),
        ("has_attachment", Value::Bool(summary.has_attachment)),
        ("preview", Value::Str(summary.preview.clone())),
        ("incomplete", Value::Bool(summary.incomplete)),
        ("thread_id", Value::Str(summary.thread_id.clone())),
        ("label_ids", list(&summary.label_ids)),
        ("unread", Value::Bool(summary.unread)),
        ("starred", Value::Bool(summary.starred)),
        ("body_fetched", Value::Bool(summary.body_fetched)),
        (
            "attachment_refs",
            Value::Arr(
                summary
                    .attachment_refs
                    .iter()
                    .map(|att| {
                        obj(vec![
                            ("name", Value::Str(att.name.clone())),
                            ("mime_type", Value::Str(att.mime_type.clone())),
                            ("size", Value::Int(att.size_bytes as i64)),
                            ("remote_id", Value::Str(att.remote_id.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ];
    if let Some(h) = &summary.list_headers {
        fields.extend([
            ("sender", Value::Str(h.sender.clone())),
            ("return_path", Value::Str(h.return_path.clone())),
            ("list_id", Value::Str(h.list_id.clone())),
            ("list_unsubscribe", Value::Str(h.list_unsubscribe.clone())),
            ("precedence", Value::Str(h.precedence.clone())),
            ("auto_submitted", Value::Str(h.auto_submitted.clone())),
        ]);
    }
    obj(fields).to_json()
}

pub(crate) fn list_headers(meta: &Value) -> MailListHeaders {
    MailListHeaders {
        reply_to: text(meta, "reply_to"),
        sender: text(meta, "sender"),
        return_path: text(meta, "return_path"),
        list_id: text(meta, "list_id"),
        list_unsubscribe: text(meta, "list_unsubscribe"),
        precedence: text(meta, "precedence"),
        auto_submitted: text(meta, "auto_submitted"),
    }
}

pub(crate) fn attachment_refs(meta: &Value) -> Vec<AttachmentRef> {
    meta.get("attachment_refs").and_then(Value::as_arr).unwrap_or(&[]).iter().map(|att| AttachmentRef {
        name: text(att, "name"),
        mime_type: text(att, "mime_type"),
        size_bytes: att.get("size").and_then(Value::as_u64).unwrap_or(0),
        remote_id: text(att, "remote_id"),
    }).collect()
}
fn source_account(source: &str) -> Option<Arc<str>> {
    source.strip_prefix("gmail:").or_else(|| source.strip_prefix("gmail-imap:")).map(Arc::from)
}

pub struct MailIndex {
    db: Connection,
    source: String,
    account: Option<Arc<str>>,
    next_id: u64,
    pub records: BTreeMap<u64, Arc<MessageSummary>>,
    pub keys: HashMap<String, (u64, String)>,
    // Ordered independently of discovery and decoder completion order.
    missing_bodies: BTreeSet<(i64, u64)>,
    terms: Vec<TextIndex>,
    term_limits: Vec<u64>,
    inbox_unread: usize,
    mailbox_counts: BTreeMap<Vec<String>, usize>,
    mailbox_snapshot: std::sync::Arc<Vec<MailboxSummary>>,
    mailboxes_dirty: bool,
}
#[derive(Default)]
pub struct CachePartition {
    records: BTreeMap<u64, Arc<MessageSummary>>,
    keys: HashMap<String, (u64, String)>,
    terms: TextIndex,
    inbox_unread: usize,
    mailbox_counts: BTreeMap<Vec<String>, usize>,
    pub read_time: Duration,
    pub build_time: Duration,
}
impl CachePartition {
    pub fn load(
        path: &Path,
        source: &str,
        (mut after, end): (u64, u64),
        progress: &AtomicU64,
        stopped: impl Fn() -> bool,
    ) -> Result<Self, String> {
        let mut loaded = Self::default();
        let account = source_account(source);
        if after >= end || stopped() { return Ok(loaded); }
        let began = Instant::now();
        let mut db = Connection::open_read_only(path, Duration::from_millis(500)).map_err(err)?;
        loaded.read_time += began.elapsed();
        while after < end {
            if stopped() { return Err("Cache loading stopped".into()); }
            let began = Instant::now();
            // Both bounds are required for the rowid seek plan. Each reader
            // owns its connection/page cache and holds only a bounded row batch.
            let rows = db.query("SELECT id,item_key,revision,metadata,terms FROM mail_documents_v1 WHERE source=? AND id>? AND id<=? ORDER BY id LIMIT 256", &[
                Sql::text(source), Sql::Integer(after as i64), Sql::Integer(end as i64),
            ]).map_err(err)?.rows;
            loaded.read_time += began.elapsed();
            if rows.is_empty() { break; }
            let count = rows.len();
            let began = Instant::now();
            for row in rows {
                if stopped() { return Err("Cache loading stopped".into()); }
                let fields: [Sql; 5] = row.try_into().map_err(|_| "Invalid cache row")?;
                let [Sql::Integer(id), Sql::Text(key), Sql::Text(revision), Sql::Text(metadata), Sql::Text(terms)] = fields else {
                    return Err("Invalid cache record".into());
                };
                if id <= 0 || id as u64 <= after || id as u64 > end {
                    return Err("Invalid cache id".into());
                }
                let id = id as u64;
                let meta = parse(metadata.as_bytes()).map_err(err)?;
                let summary = MessageSummary {
                    id,
                    account: account.clone(),
                    subject: text(&meta, "subject"),
                    message_id: text(&meta, "message_id"),
                    from: text(&meta, "from"),
                    to: text(&meta, "to"),
                    cc: text(&meta, "cc"),
                    reply_to: text(&meta, "reply_to"),
                    references: text(&meta, "references"),
                    date: meta.get("date").and_then(Value::as_i64).unwrap_or(0),
                    mailboxes: strings(&meta, "mailboxes"),
                    labels: strings(&meta, "labels"),
                    attachments: strings(&meta, "attachments"),
                    has_attachment: flag(&meta, "has_attachment", false),
                    preview: text(&meta, "preview"),
                    incomplete: flag(&meta, "incomplete", false),
                    thread_id: text(&meta, "thread_id"),
                    label_ids: strings(&meta, "label_ids"),
                    unread: flag(&meta, "unread", false),
                    starred: flag(&meta, "starred", false),
                    // Rows written before this field hold whole messages.
                    body_fetched: flag(&meta, "body_fetched", true),
                    attachment_refs: attachment_refs(&meta),
                    list_headers: meta.get("list_id").map(|_| Box::new(list_headers(&meta))),
                };
                loaded.terms.insert_terms(id, terms.lines());
                loaded.keys.insert(key, (id, revision));
                for n in 1..=summary.mailboxes.len() {
                    *loaded.mailbox_counts.entry(summary.mailboxes[..n].to_vec()).or_default() += 1;
                }
                for label in &summary.labels {
                    let path: Vec<String> = label.split(" / ").map(str::to_owned).collect();
                    for n in 1..=path.len() {
                        *loaded.mailbox_counts.entry(path[..n].to_vec()).or_default() += 1;
                    }
                }
                loaded.inbox_unread += usize::from(summary.unread_inbox());
                loaded.records.insert(id, Arc::new(summary));
                after = id;
            }
            loaded.build_time += began.elapsed();
            progress.fetch_add(count as u64, Ordering::Relaxed);
        }
        Ok(loaded)
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").into()
}
fn flag(value: &Value, key: &str, default: bool) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(default)
}
fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
impl MailIndex {
    /// Delete the cache database and its journal sidecars so the next `open`
    /// starts empty. Only derived search data lives here; the mail source is
    /// never touched. Call it with no connection open on the file.
    pub fn remove_cache(path: &Path) -> Result<(), String> {
        let sidecar = |suffix: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            match std::fs::remove_file(&name) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("{}: {e}", Path::new(&name).display())),
            }
        };
        sidecar("")?;
        sidecar("-journal")?;
        sidecar("-wal")?;
        sidecar("-shm")
    }
    pub fn open(path: &Path, source: &str) -> Result<Self, String> {
        let parent = path.parent().ok_or("Invalid cache path")?;
        let new_parent = !parent.exists();
        std::fs::create_dir_all(parent).map_err(err)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            if new_parent {
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                    .map_err(err)?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(path)
                .map_err(err)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(err)?;
        }
        if new_parent {
            // Derived text of private mail: kept out of backups where the
            // system offers that. The cache is rebuilt when it is missing.
            let _ = makepad_network::at_rest::exclude_from_backups(parent);
        }
        let mut db = Connection::open(path, Duration::from_millis(500)).map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS mail_documents_v1(id INTEGER PRIMARY KEY, source TEXT NOT NULL, item_key TEXT NOT NULL, revision TEXT NOT NULL, metadata TEXT NOT NULL, body TEXT NOT NULL, terms TEXT NOT NULL, UNIQUE(source,item_key));").map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS mail_presentations_v1(id INTEGER PRIMARY KEY, html TEXT NOT NULL);").map_err(err)?;
        // A row per message whose whole content is known; none for rows cached before it was kept.
        db.execute_batch("CREATE TABLE IF NOT EXISTS mail_rich_v1(id INTEGER PRIMARY KEY, html TEXT NOT NULL, inline BLOB NOT NULL);").map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS mail_source_state_v1(source TEXT PRIMARY KEY, cursor TEXT NOT NULL);").map_err(err)?;
        let max = db
            .query("SELECT MAX(id) FROM mail_documents_v1", &[])
            .map_err(err)?
            .rows
            .first()
            .and_then(|r| r.first())
            .and_then(Sql::as_integer)
            .unwrap_or(0);
        Ok(Self {
            db,
            source: source.into(),
            account: source_account(source),
            next_id: max as u64 + 1,
            missing_bodies: BTreeSet::new(),
            records: BTreeMap::new(),
            keys: HashMap::new(),
            terms: vec![TextIndex::default()],
            term_limits: vec![u64::MAX],
            inbox_unread: 0,
            mailbox_counts: BTreeMap::new(),
            mailbox_snapshot: Default::default(),
            mailboxes_dirty: true,
        })
    }
    /// Disjoint rowid ranges retain their independently built term indexes.
    /// Small caches avoid paying for a vocabulary and connection on every core.
    pub fn cache_ranges(&mut self, workers: usize) -> Vec<(u64, u64)> {
        let max = self.next_id.saturating_sub(1);
        let count = workers.max(1).min(max.div_ceil(2048).max(1) as usize);
        self.terms = (0..count).map(|_| TextIndex::default()).collect();
        self.term_limits = (1..=count).map(|i| (max as u128 * i as u128 / count as u128) as u64).collect();
        let mut start = 0;
        self.term_limits.iter().map(|&end| {
            let range = (start, end);
            start = end;
            range
        }).collect()
    }
    fn term_partition(&self, id: u64) -> usize {
        self.term_limits.partition_point(|&end| end < id).min(self.terms.len() - 1)
    }
    pub fn install_partition(&mut self, partition: usize, loaded: CachePartition) {
        self.inbox_unread += loaded.inbox_unread;
        self.terms[partition] = loaded.terms;
        self.missing_bodies.extend(loaded.records.values().filter(|row| !row.body_fetched).map(|row| (row.date, row.id)));
        self.records.extend(loaded.records);
        self.keys.extend(loaded.keys);
        for (path, count) in loaded.mailbox_counts {
            *self.mailbox_counts.entry(path).or_default() += count;
        }
        self.mailboxes_dirty = true;
    }
    pub fn begin(&mut self) -> Result<(), String> {
        self.db
            .execute("BEGIN IMMEDIATE", &[])
            .map(|_| ())
            .map_err(err)
    }
    pub fn commit(&mut self) -> Result<(), String> {
        self.db.execute("COMMIT", &[]).map(|_| ()).map_err(err)
    }
    fn write_document(
        &mut self,
        id: u64,
        key: &str,
        revision: &str,
        prepared: PreparedMessage,
    ) -> Result<(MessageSummary, Vec<String>), String> {
        let PreparedMessage { mut summary, body, presentation, rich, terms, json, terms_text } = prepared;
        summary.id = id;
        summary.account = self.account.clone();
        self.db.execute("INSERT OR REPLACE INTO mail_documents_v1(id,source,item_key,revision,metadata,body,terms) VALUES(?,?,?,?,?,?,?)", &[
            Sql::Integer(id as i64), Sql::text(&self.source), Sql::text(key), Sql::text(revision), Sql::text(json), Sql::text(body), Sql::text(terms_text),
        ]).map_err(err)?;
        self.db
            .execute(
                "INSERT OR REPLACE INTO mail_presentations_v1(id,html) VALUES(?,?)",
                &[Sql::Integer(id as i64), Sql::text(presentation)],
            )
            .map_err(err)?;
        match rich {
            Some(rich) => {
                let inline = encode_parts(&rich.inline_parts);
                let html = Arc::try_unwrap(rich).map(|body| body.html).unwrap_or_else(|body| body.html.clone());
                self.db.execute(
                    "INSERT OR REPLACE INTO mail_rich_v1(id,html,inline) VALUES(?,?,?)",
                    &[Sql::Integer(id as i64), Sql::text(html), Sql::blob(inline)],
                )
            }
            None => self.db.execute("DELETE FROM mail_rich_v1 WHERE id=?", &[Sql::Integer(id as i64)]),
        }
        .map_err(err)?;
        Ok((summary, terms))
    }
    pub fn upsert(
        &mut self,
        key: &str,
        revision: &str,
        prepared: PreparedMessage,
    ) -> Result<(), String> {
        let id = self.keys.get(key).map(|v| v.0).unwrap_or(self.next_id);
        // A standalone body fetch owns its transaction. Publish it to the
        // search index only after all three rows have committed together.
        let standalone = self.db.autocommit();
        if standalone { self.begin()?; }
        let write = self.write_document(id, key, revision, prepared).and_then(|row| {
            if standalone { self.commit()?; }
            Ok(row)
        });
        let (summary, terms) = match write {
            Ok(row) => row,
            Err(error) => {
                if standalone && !self.db.autocommit() {
                    self.db.execute("ROLLBACK", &[]).map_err(|why| format!("{error} (rollback failed: {why})"))?;
                }
                return Err(error);
            }
        };
        if id == self.next_id { self.next_id += 1; }
        let partition = self.term_partition(id);
        self.terms[partition].insert(id, &terms);
        self.keys.insert(key.into(), (id, revision.into()));
        if let Some(old) = self.records.remove(&id) {
            self.missing_bodies.remove(&(old.date, id));
            self.count_summary(&old, false);
        }
        if !summary.body_fetched { self.missing_bodies.insert((summary.date, id)); }
        self.count_summary(&summary, true);
        self.records.insert(id, Arc::new(summary));
        Ok(())
    }
    pub fn remove(&mut self, key: &str) -> Result<(), String> {
        if let Some((id, _)) = self.keys.remove(key) {
            self.db
                .execute(
                    "DELETE FROM mail_documents_v1 WHERE id=?",
                    &[Sql::Integer(id as i64)],
                )
                .map_err(err)?;
            if let Some(old) = self.records.remove(&id) {
                self.missing_bodies.remove(&(old.date, id));
                self.count_summary(&old, false);
            }
            let partition = self.term_partition(id);
            self.terms[partition].remove(id);
            self.db
                .execute(
                    "DELETE FROM mail_presentations_v1 WHERE id=?",
                    &[Sql::Integer(id as i64)],
                )
                .map_err(err)?;
            self.db.execute("DELETE FROM mail_rich_v1 WHERE id=?", &[Sql::Integer(id as i64)]).map_err(err)?;
        }
        Ok(())
    }
    /// Where the source's last complete sync ended.
    pub fn load_cursor(&mut self) -> Result<Option<String>, String> {
        Ok(self
            .db
            .query("SELECT cursor FROM mail_source_state_v1 WHERE source=?", &[Sql::text(&self.source)])
            .map_err(err)?
            .rows
            .first()
            .and_then(|row| row[0].as_text().map(str::to_owned)))
    }
    pub fn save_cursor(&mut self, cursor: &str) -> Result<(), String> {
        self.db
            .execute(
                "INSERT OR REPLACE INTO mail_source_state_v1(source,cursor) VALUES(?,?)",
                &[Sql::text(&self.source), Sql::text(cursor)],
            )
            .map(|_| ())
            .map_err(err)
    }
    /// Apply a label change to a cached message in place; its text, terms
    /// and body stay as they are. Returns the delta that undoes it, or
    /// `None` when the message is not cached.
    pub fn update_labels(&mut self, delta: &LabelDelta) -> Result<Option<LabelDelta>, String> {
        let Some(id) = self.keys.get(&delta.key).map(|entry| entry.0) else {
            return Ok(None);
        };
        let Some(old) = self.records.get(&id).cloned() else {
            return Ok(None);
        };
        let mut new = (*old).clone();
        if let Some(ids) = &delta.current_ids {
            new.label_ids.clone_from(ids);
        } else {
            new.label_ids.retain(|label| !delta.remove_labels.contains(label));
            for label in &delta.add_labels {
                if !new.label_ids.contains(label) {
                    new.label_ids.push(label.clone());
                }
            }
        }
        if delta.resolved_mailboxes.is_empty() {
            // Only the ids are known: the system labels place the message,
            // and the labels the person made stay as they were.
            let derived = crate::gmail::parse::resolve_labels(&new.label_ids, &Default::default());
            let hidden = matches!(derived.mailboxes.first().map(String::as_str), Some("Trash" | "Spam"));
            let mut labels = derived.labels;
            if !hidden {
                let kept: Vec<String> = old
                    .labels
                    .iter()
                    .filter(|label| !crate::gmail::parse::is_system_place(label) && !labels.contains(label))
                    .cloned()
                    .collect();
                labels.extend(kept);
            }
            new.mailboxes = derived.mailboxes;
            new.labels = labels;
            new.unread = derived.unread;
            new.starred = derived.starred;
        } else {
            new.mailboxes = delta.resolved_mailboxes.clone();
            new.labels = delta.resolved_labels.clone();
        }
        new.unread = delta.unread.unwrap_or(new.unread);
        new.starred = delta.starred.unwrap_or(new.starred);
        let undo = LabelDelta {
            key: delta.key.clone(),
            current_ids: None,
            add_labels: old.label_ids.iter().filter(|label| !new.label_ids.contains(label)).cloned().collect(),
            remove_labels: new.label_ids.iter().filter(|label| !old.label_ids.contains(label)).cloned().collect(),
            resolved_mailboxes: old.mailboxes.clone(),
            resolved_labels: old.labels.clone(),
            unread: Some(old.unread),
            starred: Some(old.starred),
        };
        if old.label_ids == new.label_ids && old.mailboxes == new.mailboxes && old.labels == new.labels
            && old.unread == new.unread && old.starred == new.starred {
            return Ok(Some(undo));
        }
        self.db
            .execute(
                "UPDATE mail_documents_v1 SET metadata=? WHERE id=?",
                &[Sql::text(summary_json(&new)), Sql::Integer(id as i64)],
            )
            .map_err(err)?;
        self.count_summary(&old, false);
        self.count_summary(&new, true);
        self.records.insert(id, Arc::new(new));
        Ok(Some(undo))
    }
    /// Replace a message's snippet with its whole text and attachment list.
    /// Its place and flags stay the index's own: they move through sync and
    /// the person's changes, and a fetch begun before one must not undo it.
    pub fn update_full_body(&mut self, id: u64, message: MailMessage) -> Result<Arc<MessageSummary>, String> {
        self.store_body(id, PreparedMessage::new(message))
    }
    pub(crate) fn store_body(&mut self, id: u64, mut message: PreparedMessage) -> Result<Arc<MessageSummary>, String> {
        let key = self.item_key(id)?;
        let (Some(old), Some(revision)) =
            (self.records.get(&id).cloned(), self.keys.get(&key).map(|entry| entry.1.clone()))
        else {
            return Err("Message is no longer cached".into());
        };
        message.keep_labels(&old);
        self.upsert(&key, &revision, message)?;
        self.records.get(&id).cloned().ok_or_else(|| "Message is no longer cached".into())
    }
    pub fn is_body_fetched(&self, id: u64) -> bool {
        self.records.get(&id).is_some_and(|row| row.body_fetched)
    }
    pub(crate) fn next_missing_body(&self, before: Option<(i64, u64)>) -> Option<(i64, u64)> {
        match before {
            Some(end) => self.missing_bodies.range(..end).next_back(),
            None => self.missing_bodies.last(),
        }.copied()
    }
    pub(crate) fn cached_body_count(&self) -> usize {
        self.records.len() - self.missing_bodies.len()
    }
    /// Count a message under its own mailbox and under every label.
    fn count_summary(&mut self, summary: &MessageSummary, add: bool) {
        if summary.unread_inbox() {
            if add { self.inbox_unread += 1; } else { self.inbox_unread -= 1; }
        }
        self.count_mailbox(&summary.mailboxes, add);
        for label in &summary.labels {
            let path: Vec<String> = label.split(" / ").map(str::to_owned).collect();
            self.count_mailbox(&path, add);
        }
    }
    fn count_mailbox(&mut self, path: &[String], add: bool) {
        for n in 1..=path.len() {
            let prefix = path[..n].to_vec();
            let count = self.mailbox_counts.entry(prefix.clone()).or_default();
            if add {
                *count += 1;
            } else {
                *count = count.saturating_sub(1);
            }
            if *count == 0 {
                self.mailbox_counts.remove(&prefix);
            }
        }
        self.mailboxes_dirty = true;
    }
    /// The source key of a cached message, to read its file again.
    pub fn item_key(&mut self, id: u64) -> Result<String, String> {
        self.db
            .query(
                "SELECT item_key FROM mail_documents_v1 WHERE id=?",
                &[Sql::Integer(id as i64)],
            )
            .map_err(err)?
            .rows
            .first()
            .and_then(|r| r[0].as_text().map(str::to_owned))
            .ok_or_else(|| "Message is no longer cached".into())
    }
    /// What the reader's HTML view shows of a message: `None` while only its metadata is
    /// known, and for a message cached before rich bodies were kept.
    pub fn rich_body(&mut self, id: u64) -> Result<Option<RichBody>, String> {
        let rows = self.db.query("SELECT html, inline FROM mail_rich_v1 WHERE id=?", &[Sql::Integer(id as i64)]).map_err(err)?.rows;
        Ok(rows.first().map(|row| RichBody {
            html: row[0].as_text().unwrap_or("").to_owned(),
            inline_parts: row[1].as_blob().map(decode_parts).unwrap_or_default(),
        }))
    }
    pub fn body(&mut self, id: u64) -> Result<String, String> {
        let markup = self
            .db
            .query(
                "SELECT html FROM mail_presentations_v1 WHERE id=?",
                &[Sql::Integer(id as i64)],
            )
            .map_err(err)?;
        if let Some(text) = markup
            .rows
            .first()
            .and_then(|r| r[0].as_text())
            .filter(|s| !s.is_empty())
        {
            return Ok(text.to_owned());
        }
        self.db
            .query(
                "SELECT body FROM mail_documents_v1 WHERE id=? AND source=?",
                &[Sql::Integer(id as i64), Sql::text(&self.source)],
            )
            .map_err(err)?
            .rows
            .first()
            .and_then(|r| r[0].as_text())
            .map(crate::presentation::plain)
            .ok_or_else(|| "Message is no longer cached".into())
    }
    pub fn search(
        &mut self,
        raw: &str,
        limit: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<SearchPage, String> {
        self.search_accounts(&mut [], raw, limit, cancelled)
    }

    /// Keep the active folder catalogue and drafts local. Rank all matches
    /// together so subject relevance, date and the result limit apply once.
    pub(crate) fn search_accounts(
        &mut self, others: &mut [MailIndex], raw: &str, limit: usize, cancelled: impl Fn() -> bool,
    ) -> Result<SearchPage, String> {
        let start = std::time::Instant::now();
        let (accounts, query): (Vec<_>, Vec<_>) = parse_query(raw)?.into_iter().partition(|part| part.field == "account");
        let mut matches = Vec::new();
        let (mut indexed, mut unread, mut inbox_unread) = (0, 0, 0);
        for index in std::iter::once(&mut *self).chain(others.iter_mut()) {
            if cancelled() { return Err("Search superseded".into()); }
            indexed += index.records.len();
            inbox_unread += index.inbox_unread;
            if accounts.iter().all(|part| {
                index.account.as_deref().is_some_and(|email| email.eq_ignore_ascii_case(&part.value)) != part.negative
            }) {
                unread += index.collect_matches(&query, &mut matches, &cancelled)?;
            }
        }
        matches.sort_unstable_by(|(sa, a), (sb, b)| {
            sb.cmp(sa).then(b.date.cmp(&a.date)).then_with(|| a.account.cmp(&b.account)).then(a.id.cmp(&b.id))
        });
        let total = matches.len();
        let hits = matches.into_iter().take(limit).map(|(_, row)| row).collect();
        if self.mailboxes_dirty {
            self.mailbox_snapshot = std::sync::Arc::new(
                self.mailbox_counts
                    .iter()
                    .map(|(path, count)| MailboxSummary {
                        path: path.clone(),
                        count: *count,
                    })
                    .collect(),
            );
            self.mailboxes_dirty = false;
        }
        Ok(SearchPage {
            hits,
            total,
            unread,
            inbox_unread,
            active_indexed: self.records.len(),
            indexed,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
            mailboxes: self.mailbox_snapshot.clone(),
        })
    }
    fn collect_matches(
        &mut self, query: &[QueryPart], matches: &mut Vec<(usize, Arc<MessageSummary>)>, cancelled: &impl Fn() -> bool,
    ) -> Result<usize, String> {
        let mut candidates: Option<BTreeSet<u64>> = None;
        for part in query {
            if part.negative
                || ["before", "after", "has", "is", "mailbox", "folder", "kind"].contains(&part.field.as_str())
            {
                continue;
            }
            for atom in document_terms(&[&part.value]) {
                let mut set = BTreeSet::new();
                for terms in &mut self.terms {
                    set.extend(terms.candidates(&atom, &cancelled).ok_or("Search superseded")?);
                }
                candidates = Some(match candidates {
                    None => set,
                    Some(old) => old.intersection(&set).copied().collect(),
                });
            }
        }
        let ids: Vec<u64> = candidates.map_or_else(
            || self.records.keys().copied().collect(),
            |s| s.into_iter().collect(),
        );
        let mut unread = 0;
        let mut seen = BTreeSet::new();
        for id in ids {
            if cancelled() {
                return Err("Search superseded".into());
            }
            let Some(row) = self.records.get(&id) else {
                continue;
            };
            let mut body = None;
            let mut yes = true;
            for part in query {
                let matched = match part.field.as_str() {
                    "mailbox" => row
                        .mailboxes
                        .iter()
                        .map(String::as_str)
                        .chain(row.labels.iter().flat_map(|l| l.split(" / ")))
                        .any(|s| search_text(s).contains(&part.value)),
                    "folder" => {
                        let own = row.mailboxes.join(" / ");
                        std::iter::once(own.as_str())
                            .chain(row.labels.iter().map(String::as_str))
                            .any(|path| {
                                let path = search_text(path);
                                path == part.value
                                    || path.starts_with(&format!("{} / ", part.value))
                            })
                    }
                    "kind" => row
                        .mailboxes
                        .last()
                        .map(String::as_str)
                        .into_iter()
                        .chain(row.labels.iter().filter_map(|l| l.rsplit(" / ").next()))
                        .any(|name| mailbox_kind(name) == Some(part.value.as_str())),
                    "from" => search_text(&row.from).contains(&part.value),
                    "to" => search_text(&row.to).contains(&part.value),
                    "subject" => search_text(&row.subject).contains(&part.value),
                    "filename" => row
                        .attachments
                        .iter()
                        .any(|a| search_text(a).contains(&part.value)),
                    "has" => part.value == "attachment" && (row.has_attachment || !row.attachments.is_empty()),
                    "is" => match part.value.as_str() {
                        "unread" => row.unread,
                        "read" => !row.unread,
                        _ => row.starred,
                    },
                    "before" | "after" => {
                        let date = makepad_civil_time::parse_iso(&part.value)
                            .ok_or("Use dates as YYYY-MM-DD")?
                            as i64
                            * 86400;
                        if part.field == "before" {
                            row.date < date
                        } else {
                            row.date >= date
                        }
                    }
                    _ => {
                        let metadata = part.field.is_empty()
                            && [&row.subject, &row.from, &row.to]
                                .iter()
                                .any(|s| search_text(s).contains(&part.value))
                            || part.field.is_empty()
                                && row
                                    .attachments
                                    .iter()
                                    .any(|a| search_text(a).contains(&part.value));
                        if metadata {
                            true
                        } else {
                            if body.is_none() {
                                body = Some(
                                    self.db
                                        .query(
                                            "SELECT body FROM mail_documents_v1 WHERE id=?",
                                            &[Sql::Integer(id as i64)],
                                        )
                                        .map_err(err)?
                                        .rows
                                        .first()
                                        .and_then(|r| r[0].as_text())
                                        .map(search_text)
                                        .unwrap_or_default(),
                                );
                            }
                            body.as_ref().unwrap().contains(&part.value)
                        }
                    }
                };
                if matched == part.negative {
                    yes = false;
                    break;
                }
            }
            if yes && (row.message_id.is_empty() || seen.insert(row.message_id.clone())) {
                unread += usize::from(row.unread);
                let score = query
                    .iter()
                    .filter(|q| !q.negative && search_text(&row.subject).contains(&q.value))
                    .count();
                matches.push((score, row.clone()));
            }
        }
        Ok(unread)
    }
}
// MIME line wrapping is presentation, not a break in an exact phrase.
fn search_text(text: &str) -> String {
    fold(text).split_whitespace().collect::<Vec<_>>().join(" ")
}
struct QueryPart {
    field: String,
    value: String,
    negative: bool,
}
fn parse_query(raw: &str) -> Result<Vec<QueryPart>, String> {
    if raw.len() > 4096 {
        return Err("Search is too long".into());
    }
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in raw.chars() {
        if escaped {
            current.push(c);
            escaped = false;
            continue;
        }
        if c == '\\' && quoted {
            escaped = true;
            continue;
        }
        if c == '"' {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            if !current.is_empty() {
                pieces.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if quoted {
        return Err("Close the quoted phrase to search".into());
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    if pieces.len() > 32 {
        return Err("Use at most 32 search terms".into());
    }
    let mut parts = Vec::new();
    for piece in pieces {
        let negative = piece.starts_with('-');
        let piece = if negative { &piece[1..] } else { &piece };
        let (field, value) = if let Some((field, value)) = piece.split_once(':') {
            if ![
                "from", "to", "subject", "body", "filename", "before", "after", "has", "is",
                "mailbox", "folder", "kind", "account",
            ]
            .contains(&field)
            {
                return Err(format!("Unknown search field: {field}"));
            }
            if field == "kind" && !MAILBOX_KINDS.contains(&value.to_ascii_lowercase().as_str()) {
                return Err(format!("Use kind: with one of {}", MAILBOX_KINDS.join(", ")));
            }
            (field.to_string(), value)
        } else {
            (String::new(), piece)
        };
        if value.is_empty() {
            return Err("Enter a value after the search field".into());
        }
        if matches!(field.as_str(), "before" | "after")
            && makepad_civil_time::parse_iso(value).is_none()
        {
            return Err("Use dates as YYYY-MM-DD".into());
        }
        if field == "has" && !value.eq_ignore_ascii_case("attachment") {
            return Err("Use has:attachment to find messages with attachments".into());
        }
        if field == "is" && !["unread", "read", "starred"].contains(&value.to_ascii_lowercase().as_str()) {
            return Err("Use is:unread, is:read or is:starred".into());
        }
        parts.push(QueryPart {
            field,
            value: search_text(value),
            negative,
        });
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gmail::testutil::TempDir;

    #[test]
    fn merged_search_keeps_account_local_ids_distinct() {
        let dir = TempDir::new("unified");
        let index = |name: &str, date| {
            let mut index = MailIndex::open(&dir.path().join(name), &format!("gmail:{name}@example.test")).unwrap();
            index.upsert("m1", "r", PreparedMessage::new(MailMessage {
                subject: "Spring".into(), mailboxes: vec!["Inbox".into()], date, unread: true,
                label_ids: vec!["INBOX".into()], ..Default::default()
            })).unwrap();
            index
        };
        let mut first = index("first", 1);
        let mut others = [index("second", 2)];
        let page = first.search_accounts(&mut others, "kind:inbox subject:spring", 10, || false).unwrap();
        assert_eq!((page.total, page.unread, page.inbox_unread, page.active_indexed), (2, 2, 2, 1));
        assert_eq!(page.hits[0].id, page.hits[1].id);
        assert_eq!(page.hits[0].account.as_deref(), Some("second@example.test"));
        for query in ["account:FIRST@example.test is:unread", "-account:second@example.test"] {
            let hit = first.search_accounts(&mut others, query, 10, || false).unwrap();
            assert_eq!(hit.total, 1);
            assert_eq!(hit.hits[0].account.as_deref(), Some("first@example.test"));
            assert_eq!(hit.inbox_unread, 2);
        }
        others[0].upsert("m2", "r", PreparedMessage::new(MailMessage {
            subject: "Summer".into(), body: "Spring".into(), date: 3, ..Default::default()
        })).unwrap();
        let ranked = first.search_accounts(&mut others, "spring", 1, || false).unwrap();
        assert_eq!(ranked.total, 3);
        assert_eq!(ranked.hits.len(), 1);
        assert_eq!(ranked.hits[0].date, 2);
        first.remove("m1").unwrap();
        let page = first.search_accounts(&mut others, "account:first@example.test", 10, || false).unwrap();
        assert_eq!((page.total, page.inbox_unread), (0, 1));
    }

    #[test]
    fn rich_bodies_are_kept_with_the_whole_message_and_go_with_it() {
        let dir = TempDir::new("index-rich");
        let cache = dir.path().join("cache").join("mail.sqlite3");
        let picture = InlinePart { content_id: "logo@test".into(), bytes: vec![0, 1, 2, 255] };
        let full = |html: &str| MailMessage {
            subject: "Spring".into(), body: "Spring is here".into(), presentation: "<p>Spring is here</p>".into(),
            html: html.into(), inline_parts: vec![picture.clone()], body_fetched: true, ..Default::default()
        };
        let mut index = MailIndex::open(&cache, "gmail:a").unwrap();
        index.begin().unwrap();
        index.upsert("m1", "rev", PreparedMessage::new(full("<p style=\"color:red\">Spring</p>"))).unwrap();
        index.upsert("m2", "rev", PreparedMessage::new(MailMessage { subject: "Listed".into(), body: "snippet".into(), ..Default::default() })).unwrap();
        index.commit().unwrap();
        let (m1, m2) = (index.keys["m1"].0, index.keys["m2"].0);
        let rich = index.rich_body(m1).unwrap().unwrap();
        assert_eq!(rich, RichBody { html: "<p style=\"color:red\">Spring</p>".into(), inline_parts: vec![picture.clone()] });
        assert_eq!(index.rich_body(m2).unwrap(), None, "a message known by its listing only has none");
        assert_eq!(index.body(m1).unwrap(), "<p>Spring is here</p>", "the sanitized presentation stays as it was");

        // A listing read again forgets the whole message; removing it removes its row.
        index.upsert("m1", "rev2", PreparedMessage::new(MailMessage { subject: "Spring".into(), ..Default::default() })).unwrap();
        assert_eq!(index.rich_body(m1).unwrap(), None);
        index.upsert("m1", "rev3", PreparedMessage::new(full(""))).unwrap();
        assert_eq!(index.rich_body(m1).unwrap().map(|rich| rich.html), Some(String::new()), "plain text: a row, without HTML");
        index.remove("m1").unwrap();
        assert_eq!(index.rich_body(m1).unwrap(), None);

        let parts = vec![picture.clone(), InlinePart { content_id: "second".into(), bytes: Vec::new() }];
        assert_eq!(decode_parts(&encode_parts(&parts)), parts);
        let blob = encode_parts(&parts);
        assert_eq!(decode_parts(&blob[..blob.len() - 1]), [picture], "a cut blob keeps what is whole");
    }

    #[test]
    fn cursor_and_label_delta_persist_across_reopen() {
        let dir = TempDir::new("index");
        let cache = dir.path().join("cache").join("mail.sqlite3");
        let message = |subject: &str, label_ids: &[&str]| MailMessage {
            message_id: format!("<{subject}@example.test>"),
            subject: subject.into(),
            from: "Ann <ann@example.test>".into(),
            cc: "Cy <cy@example.test>".into(),
            reply_to: "desk@example.test".into(),
            references: "<root@example.test>".into(),
            body: "A short snippet".into(),
            has_attachment: subject == "First",
            mailboxes: vec!["Inbox".into()],
            labels: vec!["Work / Plans".into(), "Categories / Updates".into()],
            thread_id: "thread-1".into(),
            label_ids: label_ids.iter().map(|id| id.to_string()).collect(),
            unread: true,
            ..Default::default()
        };
        {
            let mut index = MailIndex::open(&cache, "gmail:a").unwrap();
            assert_eq!(index.load_cursor().unwrap(), None, "a new cache has no position");
            index.begin().unwrap();
            index.upsert("m1", "rev", PreparedMessage::new(message("First", &["INBOX", "UNREAD", "Label_1", "CATEGORY_UPDATES"]))).unwrap();
            index.upsert("m2", "rev", PreparedMessage::new(message("Second", &["INBOX", "UNREAD"]))).unwrap();
            index.save_cursor("{\"version\":1}").unwrap();
            index.commit().unwrap();

            // Ids only: the system labels place the message, user labels stay.
            let archive = LabelDelta { key: "m1".into(), remove_labels: vec!["INBOX".into(), "UNREAD".into()], add_labels: vec!["STARRED".into()], ..Default::default() };
            let undo = index.update_labels(&archive).unwrap().expect("m1 is cached");
            let row = index.records[&index.keys["m1"].0].clone();
            assert_eq!(row.mailboxes, ["All Mail"], "archived");
            assert_eq!(row.labels, ["Categories / Updates", "Work / Plans"], "the user label is kept");
            assert_eq!((row.unread, row.starred), (false, true));
            assert_eq!(row.label_ids, ["Label_1", "CATEGORY_UPDATES", "STARRED"]);
            assert_eq!((undo.add_labels.as_slice(), undo.remove_labels.as_slice()), (&["INBOX".to_string(), "UNREAD".to_string()][..], &["STARRED".to_string()][..]));
            assert_eq!(index.update_labels(&LabelDelta { key: "absent".into(), ..Default::default() }).unwrap().map(|_| ()), None);

            // A resolved delta replaces the place outright; trash hides the labels.
            let moved = LabelDelta { key: "m2".into(), resolved_mailboxes: vec!["Sent".into()], resolved_labels: vec!["Travel".into()], remove_labels: vec!["UNREAD".into()], unread: Some(false), ..Default::default() };
            index.update_labels(&moved).unwrap();
            let trash = LabelDelta { key: "m2".into(), add_labels: vec!["TRASH".into()], remove_labels: vec!["INBOX".into()], ..Default::default() };
            let untrash = index.update_labels(&trash).unwrap().unwrap();
            let row = index.records[&index.keys["m2"].0].clone();
            assert_eq!((row.mailboxes.as_slice(), row.labels.len()), (&["Trash".to_string()][..], 0));
            index.update_labels(&untrash).unwrap();
            let row = index.records[&index.keys["m2"].0].clone();
            assert_eq!((row.mailboxes.clone(), row.labels.clone(), row.unread), (vec!["Sent".to_string()], vec!["Travel".to_string()], false), "the undo restores the place");
            let paths: Vec<String> = index.search("", 10, || false).unwrap().mailboxes.iter().map(|m| m.path.join(" / ")).collect();
            assert_eq!(paths, ["All Mail", "Categories", "Categories / Updates", "Sent", "Travel", "Work", "Work / Plans"], "folder counts follow the changes");
        }
        // Everything above is durable: a new index over the same file reads it back.
        let mut index = MailIndex::open(&cache, "gmail:a").unwrap();
        assert_eq!(index.load_cursor().unwrap().as_deref(), Some("{\"version\":1}"));
        let ranges = index.cache_ranges(1);
        let loaded = CachePartition::load(&cache, "gmail:a", ranges[0], &AtomicU64::new(0), || false).unwrap();
        index.install_partition(0, loaded);
        let row = index.records[&index.keys["m1"].0].clone();
        assert_eq!((row.mailboxes.clone(), row.unread, row.starred, row.thread_id.as_str()), (vec!["All Mail".to_string()], false, true, "thread-1"));
        assert!(!row.body_fetched, "a snippet row stays marked for a full fetch");
        assert_eq!((row.cc.as_str(), row.reply_to.as_str(), row.references.as_str()), ("Cy <cy@example.test>", "desk@example.test", "<root@example.test>"), "the reply headers are cached");
        let subjects = |index: &mut MailIndex, query: &str| -> Vec<String> {
            index.search(query, 10, || false).unwrap().hits.iter().map(|hit| hit.subject.clone()).collect()
        };
        assert_eq!(subjects(&mut index, "is:starred"), ["First"]);
        assert_eq!(subjects(&mut index, "has:attachment"), ["First"]);
        assert_eq!(subjects(&mut index, "is:unread").len(), 0);
        assert_eq!(subjects(&mut index, "is:read -is:starred"), ["Second"]);
        assert_eq!(subjects(&mut index, "snippet").len(), 2, "label changes leave the text searchable");
        assert!(index.search("is:flagged", 10, || false).is_err(), "an unknown is: value is refused");
        // Another account's position is its own.
        assert_eq!(MailIndex::open(&cache, "gmail:b").unwrap().load_cursor().unwrap(), None);
    }
}
