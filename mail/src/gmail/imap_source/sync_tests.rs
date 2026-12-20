use super::*;
use crate::{
    ai_scanner::{engine::testkit::{run_until_idle, Rig}, templates::QueryTemplateId, ScanRunStatus},
    bookkeeping::io_worker::{BookkeepingIo, IoDeps, IoReply, IoRequest},
    contacts::ContactTier,
    credentials::AccountConfigStore,
    drafts::LocalComposeStore,
    gmail::{
        client::GmailEndpoints, imap::ENDPOINT, source::tests::{results, send, wait_for},
        testutil::TempDir, xoauth2::mock::{self, Peer, EMAIL}, Transport,
    },
    mail_index::{CachePartition, MailIndex, PreparedMessage},
    mail_worker::{MailWorker, Reply, Request},
};
use std::{
    net::{SocketAddr, TcpStream},
    sync::{atomic::{AtomicBool, AtomicU64, Ordering}, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

const IMAP: Transport = Transport::GmailSmtpImap;
const KEY: &str = "imap:12:1:All Mail";
const HEADER: &str = "From: Billing <billing@example.test>\r\nTo: Accounts <accounts@example.test>\r\n\
    Subject: Invoice INV-1\r\nDate: 14 May 2023 12:00:00 +0000\r\nMessage-ID: <one@example.test>\r\n\
    Content-Type: multipart/mixed; boundary=b\r\n\r\n";
const PREVIEW: &str = "--b\r\nContent-Type: text/plain\r\n\r\nPlease find enclosed";

fn invoice() -> (String, Vec<u8>) {
    let pdf = crate::pdf_reader::testpdf::invoice("Cloud BV", "INV-1", "2023-05-14", "100.00", "21.00", "121.00");
    let encoded = String::from_utf8(makepad_base64::base64_encode(&pdf, &makepad_base64::BASE64_STANDARD)).unwrap();
    let raw = format!("{HEADER}{PREVIEW} {} zeppelin\r\n--b\r\nContent-Type: application/pdf\r\n\
        Content-Disposition: attachment; filename=\"plan.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{encoded}\r\n--b--\r\n", "notes ".repeat(350));
    (raw, pdf)
}

// One ephemeral TLS listener for discovery, parallel metadata, body reads
// and refresh. Only command names after authentication enter the trace.
struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    commands: Arc<Mutex<Vec<String>>>,
    stalled: mpsc::Receiver<mpsc::Sender<()>>,
    client: Arc<GmailClient>,
}

impl Server {
    fn new(count: u32, stall: Option<u32>) -> Self {
        let (endpoint, listener) = mock::listener(ENDPOINT);
        let address = listener.local_addr().unwrap();
        let mut client = GmailClient::new(GmailEndpoints { api_base: String::new() }, Arc::new(mock::tokens()), CancelToken::new());
        client.imap_fixture = Some(Arc::new(endpoint));
        let commands = Arc::new(Mutex::new(Vec::new()));
        let log = commands.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let end = stop.clone();
        let (entered, stalled) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut sessions = Vec::new();
            loop {
                let peer = Peer::accept(&listener);
                if end.load(Ordering::Acquire) { break; }
                let (log, entered) = (log.clone(), entered.clone());
                sessions.push(thread::spawn(move || {
                    let mut peer = peer.tls();
                    peer.reply("* OK ready\r\n");
                    peer.expect("A0 CAPABILITY\r\n");
                    peer.reply("* CAPABILITY IMAP4rev1 X-GM-EXT-1 SASL-IR AUTH=XOAUTH2\r\nA0 OK capabilities\r\n");
                    peer.expect(&format!("A1 AUTHENTICATE XOAUTH2 {}\r\n", mock::RESPONSE));
                    peer.reply("A1 OK auth\r\n");
                    while let Some(line) = peer.command() {
                        let (tag, command) = line.split_once(' ').unwrap();
                        log.lock().unwrap().push(command.to_owned());
                        let data = match command {
                            "LIST \"\" \"*\"" => "* LIST (\\All) \"/\" \"All Mail\"\r\n* LIST (\\Sent) \"/\" \"Sent\"\r\n".into(),
                            "SELECT \"All Mail\"" => "* OK [UIDVALIDITY 12] selected\r\n".into(),
                            "LOGOUT" => "* BYE done\r\n".into(),
                            q if q.starts_with("UID SEARCH ") => {
                                let ids: Vec<_> = (1..=count).map(|n| n.to_string()).collect();
                                format!("* SEARCH {}\r\n", ids.join(" "))
                            }
                            "UID FETCH 1:* (UID FLAGS X-GM-LABELS)" => (1..=count)
                                .map(|n| format!("* {n} FETCH (UID {n} FLAGS () X-GM-LABELS (\\Sent))\r\n")).collect(),
                            q if q.starts_with("UID FETCH ") => {
                                let n: u32 = q.split_whitespace().nth(2).unwrap().parse().unwrap();
                                let prefix = format!("* {n} FETCH (UID {n} FLAGS () X-GM-LABELS (\\Sent)");
                                if q.ends_with("BODY.PEEK[])") {
                                    let raw = invoice().0;
                                    peer.reply(format!("{prefix} BODY[] {{{}}}\r\n", raw.len()));
                                    if Some(n) == stall {
                                        let (resume, gate) = mpsc::channel();
                                        entered.send(resume).unwrap();
                                        if gate.recv_timeout(Duration::from_secs(3)).is_err() {
                                            peer.closed();
                                            return;
                                        }
                                    }
                                    format!("{raw})\r\n")
                                } else {
                                    assert!(q.ends_with("BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.2048>)"));
                                    let header = HEADER.replace("14 May", &format!("{} May", 13+n)).replace("INV-1", &format!("INV-{n}"));
                                    format!("{prefix} BODY[HEADER] {{{}}}\r\n{header} BODY[TEXT]<0> {{{}}}\r\n{PREVIEW})\r\n", header.len(), PREVIEW.len())
                                }
                            }
                            _ => panic!("unexpected IMAP command {command}"),
                        };
                        peer.reply(format!("{data}{tag} OK done\r\n"));
                        // Expire the scanner's connection after a date search.
                        if command == "LOGOUT" || command.starts_with("UID SEARCH SINCE") { break; }
                    }
                }));
            }
            for session in sessions { session.join().unwrap(); }
        });
        Self { address, stop, worker: Some(worker), commands, stalled, client: Arc::new(client) }
    }

    fn mailbox(&self, cx: &mut makepad_widgets::Cx, accounts: &AccountConfigStore) -> MailWorker {
        MailWorker::spawn_gmail(cx, self.client.clone(), accounts, IMAP).unwrap()
    }

    fn close(mut self) -> Vec<String> {
        self.finish().unwrap();
        self.commands.lock().unwrap().clone()
    }

    fn finish(&mut self) -> thread::Result<()> {
        if let Some(worker) = self.worker.take() {
            self.stop.store(true, Ordering::Release);
            let _ = TcpStream::connect(self.address);
            worker.join()?;
        }
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn reopened(accounts: &AccountConfigStore) -> MailIndex {
    let source = IMAP.source_id(EMAIL);
    let path = IMAP.cache_path(accounts.cache_path_for(EMAIL));
    let mut index = MailIndex::open(&path, &source).unwrap();
    let range = index.cache_ranges(1)[0];
    let partition = CachePartition::load(&path, &source, range, &AtomicU64::new(0), || false).unwrap();
    index.install_partition(0, partition);
    index
}

#[test]
fn imap_background_body_sync_populates_sqlite_and_enables_offline_full_text_search() {
    let dir = TempDir::new("imap-backfill");
    let accounts = AccountConfigStore::new(dir.path().join("accounts.json"));
    let server = Server::new(1, Some(1));
    let mut cx = makepad_widgets::Cx::new(Box::new(|_, _| {}));
    let worker = server.mailbox(&mut cx, &accounts);
    wait_for(&worker, "metadata", |reply| matches!(reply, Reply::ScanDone(_)).then_some(()));
    let resume = server.stalled.recv_timeout(Duration::from_secs(3)).unwrap();
    let cache = MailCache::new(IMAP.cache_path(accounts.cache_path_for(EMAIL)), IMAP.source_id(EMAIL));
    assert!(cache.envelope(KEY, false).unwrap().snippet.contains("Please find enclosed"));
    assert!(cache.envelope(KEY, true).is_none());
    resume.send(()).unwrap();
    wait_for(&worker, "backfill", |reply| matches!(reply, Reply::Status(s) if s == "Cached 1 / 1 messages for offline search").then_some(()));
    assert_eq!(results(&worker, 1, "ZePpElIn").total, 1);
    send(&worker, Request::Refresh);
    let summary = wait_for(&worker, "refresh", |reply| if let Reply::ScanDone(s) = reply { Some(s) } else { None });
    assert!(summary.contains("0 updated · 1 cached"), "{summary}");
    drop(worker);
    let commands = server.close();
    assert_eq!(commands.iter().filter(|q| q.contains("BODY.PEEK[]")).count(), 1);
    assert_eq!(commands.iter().filter(|q| q.contains("BODY.PEEK[HEADER]")).count(), 1);
    let mut index = reopened(&accounts);
    let page = index.search("zeppelin", 10, || false).unwrap();
    assert_eq!(page.total, 1);
    let row = &page.hits[0];
    assert!(row.body_fetched && index.body(row.id).unwrap().contains("zeppelin"));
    assert_eq!(row.attachment_refs[0].mime_type, "application/pdf");
    assert_eq!(AttachmentCache::for_account(&accounts, EMAIL).get(KEY, "att-0", "plan.pdf").unwrap().1, invoice().1);
}

#[test]
fn imap_body_backfill_yields_to_interactive_read_and_cancel() {
    let dir = TempDir::new("imap-yield");
    let accounts = AccountConfigStore::new(dir.path().join("accounts.json"));
    let server = Server::new(3, Some(3));
    let mut cx = makepad_widgets::Cx::new(Box::new(|_, _| {}));
    let worker = server.mailbox(&mut cx, &accounts);
    wait_for(&worker, "metadata", |reply| matches!(reply, Reply::ScanDone(_)).then_some(()));
    let stalled = server.stalled.recv_timeout(Duration::from_secs(3)).unwrap();
    let page = results(&worker, 1, "subject:INV-1");
    assert_eq!(page.total, 1);
    let id = page.hits[0].id;
    send(&worker, Request::Read(id));
    wait_for(&worker, "interactive body", |reply| matches!(reply, Reply::Body { id: got, text } if got == id && text.contains("zeppelin")).then_some(()));
    wait_for(&worker, "cached body", |reply| matches!(reply, Reply::MessageUpdated(row) if row.id == id && row.body_fetched).then_some(()));
    drop(worker);
    assert!(server.client.cancel_token().is_cancelled());
    drop(stalled);
    let commands = server.close();
    let reads: Vec<_> = commands.iter().filter(|q| q.contains("BODY.PEEK[]")).map(|q| q.split_whitespace().nth(2).unwrap()).collect();
    assert_eq!(reads, ["3", "1"]);
    let index = reopened(&accounts);
    assert_eq!(index.cached_body_count(), 1);
    assert!(index.is_body_fetched(id));
}

#[test]
fn imap_sent_contacts_seeding_works_without_rest() {
    let dir = TempDir::new("imap-contacts");
    let accounts = AccountConfigStore::new(dir.path().join("accounts.json"));
    let server = Server::new(1, None);
    assert_eq!(sent_key(&server.client, "<one@example.test>").unwrap().as_deref(), Some(KEY));
    let mut cx = makepad_widgets::Cx::new(Box::new(|_, _| {}));
    let worker = server.mailbox(&mut cx, &accounts);
    let observed = wait_for(&worker, "Sent contacts", |reply| match reply {
        Reply::ContactsObserved(batch) => Some(batch),
        _ => None,
    });
    let mut store = LocalComposeStore::open_memory().unwrap();
    assert_eq!(store.ingest_observations(&observed).unwrap(), 1);
    assert_eq!(store.ingest_observations(&observed).unwrap(), 0);
    let suggestions = store.contacts().suggest_for_field("accounts", false, 1_700_000_000, 10);
    assert_eq!(suggestions[0].email, "accounts@example.test");
    assert_eq!(suggestions[0].tier, ContactTier::Outgoing);
    drop(worker);
    assert!(server.close().iter().any(|q| q == "UID SEARCH X-GM-RAW \"in:sent rfc822msgid:one@example.test\""));
}

#[test]
fn imap_scan_source_serves_ai_scanner_and_bookkeeping_cache_first() {
    let rig = Rig::new("imap-scan", vec![]);
    let accounts = AccountConfigStore::new(rig.dir.path().join("accounts.json"));
    let db = IMAP.cache_path(accounts.cache_path_for(EMAIL));
    let attachments = || AttachmentCache::for_account(&accounts, EMAIL);
    let server = Server::new(1, None);
    let source = Arc::new(ImapScanSource::new(&server.client, db.clone(), attachments()));
    let year = Some("after:1672444800 before:1704153600");
    let page = source.list_ids_page(ScanScope::AllMail, year, 10, None).unwrap();
    assert_eq!(page.ids, [KEY]);
    let (raw, bytes) = invoice();
    let mut index = MailIndex::open(&db, &IMAP.source_id(EMAIL)).unwrap();
    let partial = mime::parse_message(HEADER.as_bytes(), true, None).unwrap();
    index.upsert(KEY, "imap-v1", PreparedMessage::new(partial)).unwrap();
    let full = source.fetch_full_envelope(KEY).unwrap();
    assert!(full.body_fetched && full.body_text.contains("zeppelin"));
    assert_eq!(full.attachments[0].size_bytes, bytes.len() as u64);
    assert_eq!(attachments().get(KEY, "att-0", "plan.pdf").unwrap().1, bytes);
    attachments().remove_all().unwrap();
    assert_eq!(source.fetch_attachment(KEY, &full.attachments[0], 0).unwrap(), bytes);
    assert_eq!(attachments().get(KEY, "att-0", "plan.pdf").unwrap().1, bytes);
    let message = mime::parse_message(raw.as_bytes(), false, Some(&mut |_, _, _| {})).unwrap();
    index.update_full_body(index.keys[KEY].0, message).unwrap();
    let older = MailMessage { date: 1, body_fetched: true, label_ids: vec!["INBOX".into()], ..Default::default() };
    index.upsert("imap:12:2:All Mail", "imap-v1", PreparedMessage::new(older)).unwrap();
    index.save_cursor(&Cursor(BTreeMap::from([("All Mail".into(), (12, 2))])).encode()).unwrap();
    assert_eq!(source.fetch_full_envelope("imap:13:1:All Mail").unwrap_err(), GmailError::NotFound);
    let requests = server.commands.lock().unwrap().len();
    assert_eq!(source.estimate_total(ScanScope::AllMail).unwrap(), 2);
    let first = source.list_ids_page(ScanScope::AllMail, None, 1, None).unwrap();
    assert_eq!(first.ids, [KEY]);
    let last = source.list_ids_page(ScanScope::AllMail, None, 1, first.next_page_token.as_deref()).unwrap();
    assert_eq!(last.ids, ["imap:12:2:All Mail"]);
    assert!(last.next_page_token.is_none());
    assert_eq!(source.list_ids_page(ScanScope::AllMail, year, 10, None).unwrap().ids, [KEY]);
    assert!(source.list_ids_page(ScanScope::Inbox, year, 10, None).unwrap().ids.is_empty());
    assert_eq!(source.fetch_envelope(KEY).unwrap().subject, "Invoice INV-1");
    assert_eq!(source.fetch_full_envelope(KEY).unwrap().body_text, full.body_text);
    assert_eq!(source.fetch_attachment(KEY, &full.attachments[0], 0).unwrap(), bytes);
    let mut scanner = rig.build_with_mail(1, source.clone(), Box::new(|_| {}));
    rig.create(&mut scanner, QueryTemplateId::Invoices, "all of 2023", false);
    run_until_idle(&mut scanner);
    let boxes = rig.mailboxes(&mut scanner);
    assert_eq!(boxes[0].status, ScanRunStatus::Completed);
    assert_eq!(boxes[0].progress.matched, 1);
    assert_eq!(rig.screened(), [KEY]);
    assert!(rig.agent_log()[KEY].iter().any(|tool| tool == "read_pdf_attachment"));

    let mut io = BookkeepingIo::new(IoDeps::for_account(Some(&server.client), &accounts, EMAIL, IMAP));
    let never = AtomicBool::new(false);
    let answer = io.handle(IoRequest::SearchMail {
        id: 1, query: "zeppelin".into(), date_from: Some("2023-04-01".into()), date_to: Some("2023-06-30".into()), limit: 10,
    }, &never);
    assert!(matches!(answer, IoReply::Tool { is_error: false, ref seen, .. } if seen.len() == 1 && seen[0].msg_key == KEY), "{answer:?}");
    let answer = io.handle(IoRequest::FetchEmailPreview { id: 2, msg_key: KEY.into() }, &never);
    assert!(matches!(answer, IoReply::EmailPreview { result: Ok((ref mail, _)), .. } if mail.body_text.contains("zeppelin") && mail.attachments[0].is_pdf));
    let answer = io.handle(IoRequest::FetchPdfAttachment { id: 3, msg_key: KEY.into(), attachment_id: "att-0".into() }, &never);
    assert!(matches!(answer, IoReply::PdfAttachment { result: Ok((ref path, _, _)), .. } if std::fs::read(path).unwrap() == bytes));
    assert_eq!(server.commands.lock().unwrap().len(), requests, "cached reads never touch IMAP");
    source.shutdown();
    assert_eq!(source.fetch_full_envelope(KEY).unwrap_err(), GmailError::Cancelled);
    assert!(!server.client.cancel_token().is_cancelled());
    drop(scanner);
    drop(source);
    let trace = server.close();
    assert!(trace.iter().any(|q| q == "UID SEARCH SINCE 31-Dec-2022 BEFORE 02-Jan-2024"));
    assert_eq!(trace.iter().filter(|q| q.contains("BODY.PEEK[]")).count(), 2);
}
