//! Gmail's All Mail, Junk and Trash are disjoint UID namespaces. Other
//! folders are labels on those messages, so a label never creates a copy.
use super::{client::GmailClient, imap::{Fetch, Imap, Mailbox}, parse, smtp, GmailError};
use crate::{
    ai_scanner::{
        engine::ScanMailSource, mail_cache::{parse_cache_query, MailCache}, tools::attachment_tool_id,
        ScanEnvelope, ScanScope,
    },
    attachment_cache::{is_pdf_attachment, AttachmentCache, MAX_ATTACHMENT_BYTES},
    mime, source::*,
};
use makepad_network::blocking_http::CancelToken;
use makepad_strict_json::{parse as json, Value};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, TaskPool};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

#[derive(Debug, PartialEq, Eq)]
struct Uid {
    mailbox: String,
    validity: u32,
    number: u32,
}

impl Uid {
    fn key(&self) -> String {
        format!("imap:{}:{}:{}", self.validity, self.number, self.mailbox)
    }
    fn parse(key: &str) -> Result<Self, String> {
        let mut fields = key.strip_prefix("imap:").ok_or("Invalid IMAP key")?.splitn(3, ':');
        let mut number = || fields.next().and_then(|v| v.parse::<u32>().ok()).filter(|v| *v > 0).ok_or("Invalid UID");
        let (validity, number) = (number()?, number()?);
        let mailbox = fields.next().filter(|v| !v.is_empty()).ok_or("Missing mailbox")?.into();
        Ok(Self { mailbox, validity, number })
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Cursor(BTreeMap<String, (u32, u32)>);

impl Cursor {
    fn decode(encoded: Option<&str>) -> Self {
        let mut cursor = Self::default();
        if let Some(Value::Obj(records)) = encoded.and_then(|s| json(s.as_bytes()).ok()) {
            for (name, value) in records {
                let Some([validity, last]) = value.as_arr() else { continue };
                let as_uid = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
                if let (Some(validity), Some(last)) = (as_uid(validity), as_uid(last)) {
                    cursor.0.insert(name, (validity, last));
                }
            }
        }
        cursor
    }
    fn encode(&self) -> String {
        Value::Obj(self.0.iter().map(|(name, &(validity, last))| {
            (name.clone(), Value::Arr(vec![Value::Int(validity.into()), Value::Int(last.into())]))
        }).collect()).to_json()
    }
    fn after(&self, name: &str, validity: u32) -> u32 {
        self.0.get(name).filter(|(old, _)| *old == validity).map_or(0, |(_, last)| *last)
    }
}

fn has(flags: &[String], name: &str) -> bool {
    flags.iter().any(|flag| flag.eq_ignore_ascii_case(name))
}

fn namespaces(list: Vec<Mailbox>) -> Result<Vec<Mailbox>, GmailError> {
    let mut selected = Vec::new();
    let mut inbox = None;
    let mut sent = None;
    for mailbox in list {
        if has(&mailbox.flags, "\\Noselect") {
            continue;
        }
        if has(&mailbox.flags, "\\All") || has(&mailbox.flags, "\\AllMail") {
            selected.insert(0, mailbox);
        } else if has(&mailbox.flags, "\\Trash") || has(&mailbox.flags, "\\Junk") || has(&mailbox.flags, "\\Spam") {
            selected.push(mailbox);
        } else if mailbox.name.eq_ignore_ascii_case("INBOX") {
            inbox = Some(mailbox);
        } else if has(&mailbox.flags, "\\Sent") {
            sent = Some(mailbox);
        }
    }
    if !selected.first().is_some_and(|m| has(&m.flags, "\\All") || has(&m.flags, "\\AllMail")) {
        if let Some(sent) = sent { selected.insert(0, sent); }
        selected.insert(0, inbox.ok_or_else(|| GmailError::Protocol("IMAP listed no readable inbox".into()))?);
    }
    Ok(selected)
}

struct Inventory {
    entries: VecDeque<(Uid, Vec<String>, Vec<String>)>,
    cursor: Cursor,
}

fn discover(reader: &ImapReader, old: Cursor) -> Result<Inventory, GmailError> {
    let mut imap = Imap::for_client(&reader.client)?;
    let mut cursor = Cursor::default();
    let mut recent = VecDeque::new();
    let mut existing = VecDeque::new();
    for mailbox in namespaces(imap.list()?)? {
        let name = &mailbox.name;
        let validity = imap.select(name)?;
        let role = reader.selected(&mailbox, validity);
        let last = old.after(name, validity);
        // SEARCH checks deletions. A partial response to FETCH must never
        // cause the worker to prune messages or advance a cursor.
        let uids = imap.search(0)?;
        let mut states = if uids.is_empty() { Vec::new() } else { imap.search_flags()? };
        states.sort_unstable_by_key(|row| row.0);
        if !uids.iter().copied().eq(states.iter().map(|row| row.0)) {
            return Err(GmailError::Unavailable("IMAP inventory changed. Retrying on the next sync.".into()));
        }
        cursor.0.insert(name.clone(), (validity, last.max(uids.last().copied().unwrap_or(0))));
        for (number, flags, mut labels) in states.into_iter().rev() {
            include_role(&mut labels, role);
            let uid = Uid { mailbox: name.clone(), validity, number };
            let queue = if number > last { &mut recent } else { &mut existing };
            queue.push_back((uid, flags, labels));
        }
    }
    imap.logout()?;
    recent.append(&mut existing);
    Ok(Inventory { entries: recent, cursor })
}

pub struct ImapSource {
    id: String,
    reader: Arc<ImapReader>,
    mode: smtp::Mode,
    pool: Option<TaskPool>,
    cursor: Cursor,
    discovery: Option<TaskHandle<Result<Inventory, GmailError>>>,
    inventory: Option<Inventory>,
}

impl ImapSource {
    pub fn new(client: Arc<GmailClient>, mode: smtp::Mode) -> Self {
        Self::for_account(client, mode, None)
    }
    pub(crate) fn for_account(client: Arc<GmailClient>, mode: smtp::Mode, attachments: Option<AttachmentCache>) -> Self {
        Self {
            id: super::Transport::GmailSmtpImap.source_id(client.tokens().email()),
            reader: Arc::new(ImapReader::new(client, attachments)),
            mode,
            pool: None, cursor: Cursor::default(), discovery: None, inventory: None,
        }
    }
}

impl MailSource for ImapSource {
    fn id(&self) -> &str { &self.id }
    fn reader(&self) -> Arc<dyn MailReader> { self.reader.clone() }
    fn backfill_bodies(&self) -> bool { !self.reader.client.cancelled() }
    fn mutator(&self) -> Option<Arc<dyn MailMutator>> {
        Some(Arc::new(Adapter { reader: self.reader.clone(), mode: self.mode }))
    }
    fn max_concurrent_reads(&self, _: usize) -> usize { super::source::MAX_CONCURRENT_READS }
    fn poll_interval(&self) -> std::time::Duration { super::source::POLL_INTERVAL }
    fn is_auth_required(&self) -> Option<String> { self.reader.client.tokens().reauth_reason() }
    fn configure_workers(&mut self, pool: TaskPool) { self.pool = Some(pool); }
    fn begin_sync(&mut self, cursor: Option<&str>) -> Result<(), String> {
        self.cursor = Cursor::decode(cursor);
        self.inventory = None;
        Ok(())
    }
    fn next_batch(&mut self, budget: usize) -> Result<SourceBatch, String> {
        if self.inventory.is_none() {
            if let Some(job) = &mut self.discovery {
                let Some(result) = job.try_take() else { return Ok(SourceBatch::default()) };
                self.discovery = None;
                match result.map_err(|_| "IMAP inventory stopped")? {
                    Ok(inventory) => self.inventory = Some(inventory),
                    Err(error) => return Ok(SourceBatch {
                        notice: Some(error.to_string()), complete: true, ..Default::default()
                    }),
                }
            } else {
                let pool = self.pool.as_ref().ok_or("IMAP requires a worker pool")?;
                let reader = self.reader.clone();
                let cursor = std::mem::take(&mut self.cursor);
                self.discovery = Some(pool.submit_named(Class::Visible, "mail-imap-list", move || discover(&reader, cursor))
                    .map_err(|error| error.to_string())?);
                return Ok(SourceBatch::default());
            }
        }
        let inventory = self.inventory.as_mut().ok_or("Missing IMAP inventory")?;
        let mut entries = Vec::new();
        let mut label_updates = Vec::new();
        for (uid, flags, labels) in inventory.entries.drain(..budget.min(inventory.entries.len())) {
            // A UID's MIME is immutable within this UIDVALIDITY. Changes to
            // flags and labels never require downloading the body again.
            let key = uid.key();
            let (ids, places) = membership(&uid.mailbox, &flags, labels);
            label_updates.push(LabelDelta {
                key: key.clone(), current_ids: Some(ids), resolved_mailboxes: places.mailboxes,
                resolved_labels: places.labels, unread: Some(places.unread), starred: Some(places.starred),
                ..Default::default()
            });
            entries.push(SourceEntry { key, revision: "imap-v1".into() });
        }
        let complete = inventory.entries.is_empty();
        Ok(SourceBatch {
            entries, label_updates, complete, full_inventory: complete,
            cursor: complete.then(|| inventory.cursor.encode()), ..Default::default()
        })
    }
}

#[derive(Default)]
struct Sessions {
    idle: Vec<(String, u32, Imap)>,
    // Gmail may omit the selected folder itself from X-GM-LABELS.
    folders: BTreeMap<String, (u32, Option<&'static str>)>,
}

fn include_role(labels: &mut Vec<String>, role: Option<&str>) {
    if let Some(role) = role.filter(|role| !has(labels, role)) {
        labels.push(role.into());
    }
}

struct ImapReader {
    client: Arc<GmailClient>,
    attachments: Option<AttachmentCache>,
    // Move a session out before I/O. Only one reader owns it at a time.
    sessions: Mutex<Sessions>,
}

impl ImapReader {
    fn new(client: Arc<GmailClient>, attachments: Option<AttachmentCache>) -> Self {
        Self { client, attachments, sessions: Mutex::default() }
    }
    fn selected(&self, mailbox: &Mailbox, validity: u32) -> Option<&'static str> {
        let role = ["\\Sent", "\\Trash", "\\Junk", "\\Spam"].into_iter().find(|role| has(&mailbox.flags, role));
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.folders.insert(mailbox.name.clone(), (validity, role));
        sessions.idle.retain(|(name, prior, _)| *name != mailbox.name || *prior == validity);
        role
    }
    fn fetch(&self, uid: &Uid, preview: bool) -> Result<Fetch, GmailError> {
        if self.client.cancelled() { return Err(GmailError::Cancelled); }
        self.client.tokens().valid_access_token(self.client.cancel_token())?;
        let (cached, role) = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            // The index writer can discover a new UIDVALIDITY before an
            // independent scanner does. A fresh SELECT decides in that case.
            let role = sessions.folders.get(&uid.mailbox).and_then(|(validity, role)| {
                if *validity == uid.validity { *role } else { None }
            });
            let idle = &mut sessions.idle;
            let cached = match idle.iter().position(|(name, validity, _)| name == &uid.mailbox && *validity == uid.validity) {
                Some(at) => Some(idle.swap_remove(at)),
                None => idle.pop(),
            };
            (cached, role)
        };
        let read = |mut session: Imap, select: bool| {
            if select && session.select(&uid.mailbox)? != uid.validity {
                return Err(GmailError::NotFound);
            }
            let message = if preview { session.fetch_preview(uid.number)? } else { session.fetch(uid.number)? };
            self.recycle(uid.mailbox.clone(), uid.validity, session);
            let mut message = message.ok_or(GmailError::NotFound)?;
            include_role(&mut message.labels, role);
            Ok(message)
        };
        if let Some((name, validity, session)) = cached {
            match read(session, name != uid.mailbox || validity != uid.validity) {
                // Idle connections can expire between scans. Only replay a
                // PEEK, and only after checking UIDVALIDITY on a new session.
                Err(GmailError::Unavailable(_)) => {}
                other => return other,
            }
        }
        read(self.open(uid)?, false)
    }
    fn recycle(&self, mailbox: String, validity: u32, session: Imap) {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if sessions.idle.len() < super::source::MAX_CONCURRENT_READS {
            sessions.idle.push((mailbox, validity, session));
        }
    }
    fn open(&self, uid: &Uid) -> Result<Imap, GmailError> {
        let mut session = Imap::for_client(&self.client)?;
        if session.select(&uid.mailbox)? != uid.validity {
            return Err(GmailError::NotFound);
        }
        Ok(session)
    }
    fn message(&self, key: &str, preview: bool) -> Result<MailMessage, GmailError> {
        let uid = Uid::parse(key).map_err(GmailError::Protocol)?;
        let fetch = self.fetch(&uid, preview)?;
        let mut keep = |index, att: &AttachmentRef, bytes: &[u8]| {
            let Some(cache) = &self.attachments else { return };
            if self.client.cancelled() || bytes.len() > MAX_ATTACHMENT_BYTES || !is_pdf_attachment(&att.name, &att.mime_type) {
                return;
            }
            let id = attachment_tool_id(index);
            if cache.existing_path(key, &id, &att.name).is_none() {
                // A failed cache write must not discard the searchable text.
                let _ = cache.put(key, &id, &att.name, bytes);
            }
        };
        let message = mime::parse_message(&fetch.body, preview, Some(&mut keep)).map_err(GmailError::Protocol)?;
        Ok(decode(&uid.mailbox, fetch, message))
    }
    fn file(&self, key: &str, name: &str, index: usize) -> Result<MailAttachment, GmailError> {
        let uid = Uid::parse(key).map_err(GmailError::Protocol)?;
        let id = attachment_tool_id(index);
        if let Some((_, bytes)) = self.attachments.as_ref().and_then(|cache| cache.get(key, &id, name)) {
            return Ok(MailAttachment { name: name.into(), bytes });
        }
        let message = self.fetch(&uid, false)?;
        let file = mime::attachment(&message.body, index).map_err(GmailError::Protocol)?.ok_or(GmailError::NotFound)?;
        if !name.is_empty() && name != file.name { return Err(GmailError::NotFound); }
        if let Some(cache) = &self.attachments {
            if !self.client.cancelled() && file.bytes.len() <= MAX_ATTACHMENT_BYTES {
                let _ = cache.put(key, &id, &file.name, &file.bytes);
            }
        }
        Ok(MailAttachment { name: file.name, bytes: file.bytes })
    }
}

fn read_error(error: GmailError) -> String {
    if error == GmailError::NotFound { READ_GONE.into() } else { error.to_string() }
}

fn membership(mailbox: &str, flags: &[String], mut labels: Vec<String>) -> (Vec<String>, parse::ResolvedLabels) {
    labels.sort_unstable();
    let mut names = parse::LabelMap::new();
    let mut ids = Vec::new();
    if mailbox.eq_ignore_ascii_case("INBOX") {
        ids.push("INBOX".to_string());
    }
    for label in labels {
        let id = match label.to_ascii_uppercase().as_str() {
            "\\INBOX" => "INBOX",
            "\\SENT" => "SENT",
            "\\DRAFT" => "DRAFT",
            "\\JUNK" | "\\SPAM" => "SPAM",
            "\\TRASH" => "TRASH",
            "\\IMPORTANT" => "IMPORTANT",
            "\\STARRED" => "STARRED",
            _ => {
                let id = format!("imap:{label}");
                names.insert(id.clone(), label);
                ids.push(id);
                continue;
            }
        };
        if !ids.iter().any(|old| old == id) { ids.push(id.into()); }
    }
    if !has(flags, "\\Seen") { ids.push("UNREAD".into()); }
    if has(flags, "\\Flagged") && !has(&ids, "STARRED") { ids.push("STARRED".into()); }
    if has(flags, "\\Draft") && !has(&ids, "DRAFT") { ids.push("DRAFT".into()); }
    let places = parse::resolve_labels(&ids, &names);
    (ids, places)
}

fn decode(mailbox: &str, fetch: Fetch, mut message: MailMessage) -> MailMessage {
    let (ids, places) = membership(mailbox, &fetch.flags, fetch.labels);
    message.mailboxes = places.mailboxes;
    message.labels = places.labels;
    message.unread = places.unread;
    message.starred = places.starred;
    message.label_ids = ids;
    message
}

impl MailReader for ImapReader {
    fn read(&self, entry: &SourceEntry) -> Result<MailMessage, String> {
        self.message(&entry.key, true).map_err(read_error)
    }
    fn fetch_full(&self, entry: &SourceEntry) -> Result<MailMessage, String> {
        self.message(&entry.key, false).map_err(read_error)
    }
    fn attachment(&self, entry: &SourceEntry, index: usize) -> Result<MailAttachment, String> {
        self.file(&entry.key, "", index).map_err(read_error)
    }
    fn attachment_by_ref(&self, entry: &SourceEntry, att: &AttachmentRef, index: usize) -> Result<MailAttachment, String> {
        self.file(&entry.key, &att.name, index).map_err(read_error)
    }
}

struct Adapter {
    reader: Arc<ImapReader>,
    mode: smtp::Mode,
}

impl MailMutator for Adapter {
    fn modify(&self, key: &str, op: MailMutation) -> Result<(), String> {
        let uid = Uid::parse(key)?;
        let mut imap = self.reader.open(&uid).map_err(read_error)?;
        imap.modify(uid.number, op).map_err(|e| e.to_string())?;
        let _ = imap.logout();
        Ok(())
    }
    fn send(&self, draft: &OutgoingMessage) -> SendOutcome {
        let recipients = match draft.recipients() {
            Ok(recipients) => recipients,
            Err(error) => return SendOutcome::Refused(error),
        };
        let mime = match mime::build_rfc5322_message(draft) {
            Ok(raw) => raw,
            Err(error) => return SendOutcome::Refused(error),
        };
        smtp::send(self.reader.client.tokens(), self.reader.client.cancel_token(), self.mode, &recipients, &mime)
    }
}

/// IMAP has no server page tokens. Hold one enumeration, and persist the
/// last returned UID as the resume point if the scanner is restarted.
struct Listing {
    scope: ScanScope,
    query: String,
    after_key: Option<String>,
    total: u64,
    remaining: VecDeque<String>,
}

pub struct ImapScanSource {
    reader: ImapReader,
    cache: MailCache,
    listing: Mutex<Option<Listing>>,
}

impl ImapScanSource {
    pub fn new(client: &GmailClient, mail_db: std::path::PathBuf, attachments: AttachmentCache) -> Self {
        let source = super::Transport::GmailSmtpImap.source_id(client.tokens().email());
        let client = Arc::new(client.with_cancel(CancelToken::new()));
        Self {
            reader: ImapReader::new(client, Some(attachments)),
            cache: MailCache::new(mail_db, source),
            listing: Mutex::new(None),
        }
    }

    fn check(&self) -> Result<(), GmailError> {
        if self.reader.client.cancelled() { Err(GmailError::Cancelled) } else { Ok(()) }
    }

    fn list(&self, scope: ScanScope, query: &str) -> Result<Listing, GmailError> {
        self.check()?;
        // Both callers append padded epoch bounds after the search terms.
        // Leave quoted phrases and Gmail operators intact for X-GM-RAW.
        let (mut text, mut after, mut before) = (query.trim(), None, None);
        while let Some(word) = text.split_whitespace().next_back() {
            let Some((name, value)) = word.split_once(':') else { break };
            let Ok(seconds) = value.parse::<i64>() else { break };
            match name {
                "after" if after.is_none() => after = Some(seconds),
                "before" if before.is_none() => before = Some(seconds),
                _ => break,
            }
            text = text[..text.len() - word.len()].trim_end();
        }
        let mut cached = Vec::new();
        let cursor = self.cache.cursor();
        let inventory = Cursor::decode(cursor.as_deref());
        let mut complete = !inventory.0.is_empty();
        if let Some(terms) = parse_cache_query(text) {
            let needs_content = terms.iter().any(|term| term.needs_content());
            let read = self.cache.visit(&terms, after, before, |_| self.reader.client.cancelled(), |env, matches| {
                if has(&env.label_ids, "SPAM") || has(&env.label_ids, "TRASH")
                    || (scope == ScanScope::Inbox && !has(&env.label_ids, "INBOX")) { return; }
                let Ok(uid) = Uid::parse(&env.msg_key) else { complete = false; return };
                if inventory.after(&uid.mailbox, uid.validity) < uid.number { complete = false; }
                if needs_content && !env.body_fetched { complete = false; }
                if matches { cached.push((env.date_unix, uid.number, env.msg_key)); }
            });
            complete &= read;
        } else {
            complete = false;
        }
        self.check()?;
        let remaining = if complete && self.cache.cursor() == cursor {
            cached.sort_unstable_by(|a, b| b.cmp(a));
            cached.into_iter().map(|(_, _, key)| key).collect()
        } else {
            let mut session = Imap::for_client(&self.reader.client)?;
            let mut keys = VecDeque::new();
            let mut selected = None;
            for mailbox in namespaces(session.list()?)? {
                if ["\\Junk", "\\Spam", "\\Trash"].iter().any(|flag| has(&mailbox.flags, flag)) { continue; }
                let inbox = mailbox.name.eq_ignore_ascii_case("INBOX");
                if scope == ScanScope::Inbox && has(&mailbox.flags, "\\Sent") { continue; }
                let raw = if scope == ScanScope::Inbox && !inbox { format!("in:inbox {text}") } else { text.to_owned() };
                let validity = session.select(&mailbox.name)?;
                self.reader.selected(&mailbox, validity);
                let numbers = session.search_range(after, before, raw.trim())?;
                for number in numbers.into_iter().rev() {
                    keys.push_back(Uid { mailbox: mailbox.name.clone(), validity, number }.key());
                }
                selected = Some((mailbox.name, validity));
            }
            if let Some((name, validity)) = selected {
                self.reader.recycle(name, validity, session);
            }
            keys
        };
        Ok(Listing { scope, query: query.into(), total: remaining.len() as u64, remaining, after_key: None })
    }

    fn envelope(&self, key: &str, full: bool) -> Result<ScanEnvelope, GmailError> {
        self.check()?;
        if let Some(env) = self.cache.envelope(key, full) { return Ok(env); }
        let message = self.reader.message(key, !full)?;
        Ok(ScanEnvelope::from_message(key, message))
    }
}

impl ScanMailSource for ImapScanSource {
    fn searches_mail_index(&self) -> bool { true }

    fn estimate_total(&self, scope: ScanScope) -> Result<u64, GmailError> {
        let listing = self.list(scope, "")?;
        let total = listing.total;
        *self.listing.lock().unwrap_or_else(|e| e.into_inner()) = Some(listing);
        Ok(total)
    }

    fn list_ids_page(&self, scope: ScanScope, q: Option<&str>, max_results: u32, token: Option<&str>) -> Result<parse::MessageListPage, GmailError> {
        self.check()?;
        let query = q.unwrap_or("");
        let saved = self.listing.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut listing = match saved.filter(|l| l.scope == scope && l.query == query && l.after_key.as_deref() == token) {
            Some(listing) => listing,
            None => {
                let mut listing = self.list(scope, query)?;
                if let Some(key) = token {
                    // When a UID disappeared, restart the listing. The scanner
                    // de-duplicates persisted ids, so no unseen mail is skipped.
                    if let Some(at) = listing.remaining.iter().position(|k| k == key) {
                        listing.remaining.drain(..=at);
                    }
                }
                listing
            }
        };
        let count = listing.remaining.len().min(max_results.max(1) as usize);
        let ids: Vec<_> = listing.remaining.drain(..count).collect();
        let result_size_estimate = Some(listing.total);
        let mut next_page_token = None;
        if !listing.remaining.is_empty() {
            next_page_token = ids.last().cloned();
            listing.after_key = next_page_token.clone();
            *self.listing.lock().unwrap_or_else(|e| e.into_inner()) = Some(listing);
        }
        Ok(parse::MessageListPage { ids, next_page_token, result_size_estimate })
    }

    fn fetch_envelope(&self, key: &str) -> Result<ScanEnvelope, GmailError> {
        self.envelope(key, false)
    }

    fn fetch_full_envelope(&self, key: &str) -> Result<ScanEnvelope, GmailError> {
        self.envelope(key, true)
    }

    fn fetch_attachment(&self, key: &str, att: &AttachmentRef, index: usize) -> Result<Vec<u8>, GmailError> {
        self.check()?;
        self.reader.file(key, &att.name, index).map(|file| file.bytes)
    }

    fn shutdown(&self) {
        self.reader.client.cancel_token().cancel();
    }
}

/// A pending SMTP submission must be checked against the server, even if
/// the local Sent inventory has not caught up yet.
pub(crate) fn sent_key(client: &GmailClient, message_id: &str) -> Result<Option<String>, GmailError> {
    let id = mime::message_id_value(message_id).map_err(GmailError::Protocol)?;
    let mut session = Imap::for_client(client)?;
    let folders = session.list()?;
    let mut readable = folders.iter().filter(|m| !has(&m.flags, "\\Noselect"));
    let folder = readable.clone().find(|m| has(&m.flags, "\\All") || has(&m.flags, "\\AllMail"))
        .or_else(|| readable.find(|m| has(&m.flags, "\\Sent")))
        .ok_or_else(|| GmailError::Unavailable("IMAP Sent mailbox unavailable".into()))?;
    let validity = session.select(&folder.name)?;
    let ids = session.search_range(None, None, &format!("in:sent rfc822msgid:{id}"))?;
    match ids.as_slice() {
        [] => Ok(None),
        [number] => Ok(Some(Uid { mailbox: folder.name.clone(), validity, number: *number }.key())),
        _ => Err(GmailError::Terminal("Multiple Sent copies match. Check Sent before proceeding.".into())),
    }
}

#[cfg(test)]
mod sync_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_and_message_keys_are_scoped_by_mailbox_and_validity() {
        let cursor = Cursor(BTreeMap::from([("a:b".into(), (12, 88)), ("Inbox".into(), (4, 3))]));
        let restored = Cursor::decode(Some(&cursor.encode()));
        assert_eq!(restored, cursor);
        assert_eq!(restored.after("a:b", 12), 88);
        assert_eq!(restored.after("a:b", 13), 0);
        let key = Uid { mailbox: "a:b".into(), validity: 12, number: 88 };
        assert_eq!(Uid::parse(&key.key()).unwrap(), key);
        assert!(Uid::parse("imap:12:0:a").is_err());
        let next = Uid { validity: 13, ..key };
        assert_ne!(next.key(), "imap:12:88:a:b");
    }

    #[test]
    fn inventory_moves_the_cursor_only_on_the_last_batch_and_reuses_mime() {
        let client = crate::gmail::client::tests::test_client("http://127.0.0.1:0", "unused");
        let mut source = ImapSource::new(client, smtp::Mode::Implicit);
        let cursor = Cursor(BTreeMap::from([("All".into(), (12, 88))]));
        let uid = |number| Uid { mailbox: "All".into(), validity: 12, number };
        source.inventory = Some(Inventory {
            entries: VecDeque::from([
                (uid(88), vec![], vec!["\\Inbox".into()]),
                (uid(87), vec!["\\Seen".into()], vec!["Project".into()]),
            ]),
            cursor,
        });
        let first = source.next_batch(1).unwrap();
        assert!(!first.complete && !first.full_inventory && first.cursor.is_none());
        assert_eq!(first.label_updates[0].unread, Some(true));
        let last = source.next_batch(1).unwrap();
        assert!(last.full_inventory && last.complete);
        assert_eq!(Cursor::decode(last.cursor.as_deref()).after("All", 12), 88);
        assert_eq!(last.label_updates[0].resolved_labels, ["Project"]);
        source.inventory.as_mut().unwrap().entries.push_back((uid(88), vec!["\\Seen".into()], vec![]));
        let changed = source.next_batch(1).unwrap();
        assert_eq!(changed.label_updates[0].unread, Some(false));
        assert_eq!(changed.entries[0].key, first.entries[0].key);
        assert_eq!(changed.entries[0].revision, first.entries[0].revision);
    }

    #[test]
    fn labels_and_flags_share_one_mime_message() {
        let fetch = Fetch {
            uid: 5, flags: vec!["\\Flagged".into()], labels: vec!["\\Inbox".into(), "Projects/Mail".into()],
            body: b"From: a@example.test\r\nSubject: test\r\nCc: b@example.test\r\n\r\nhello".to_vec(),
        };
        let message = mime::parse(&fetch.body).unwrap();
        let mail = decode("All Mail", fetch, message);
        assert_eq!(mail.mailboxes, ["Inbox"]);
        assert_eq!(mail.labels, ["Projects / Mail"]);
        assert!(mail.unread && mail.starred && mail.body_fetched);
        assert_eq!(mail.cc, "b@example.test");
    }
}
