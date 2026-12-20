//! An IMAP connection has one owner. Only UIDs within a selected
//! UIDVALIDITY namespace are exposed to the index.
use super::{
    oauth::TokenManager,
    xoauth2::{authenticate, challenge, AuthError, Endpoint, Wire},
    GmailError,
};
use crate::{credentials::SecretString, source::MailMutation};
use makepad_network::blocking_http::CancelToken;

pub(super) const ENDPOINT: Endpoint = Endpoint::new("imap.gmail.com", 993);

pub struct Imap {
    wire: Wire,
    next_tag: u64,
    selected: Option<u32>,
}

#[derive(Debug)]
pub struct Mailbox {
    pub name: String,
    pub flags: Vec<String>,
}

#[derive(Debug)]
pub struct Fetch {
    pub uid: u32,
    pub body: Vec<u8>,
    pub labels: Vec<String>,
    pub flags: Vec<String>,
}

fn invalid() -> GmailError {
    GmailError::Protocol("Malformed IMAP response".into())
}

fn disconnected() -> GmailError {
    GmailError::Unavailable("IMAP server closed the session".into())
}

fn quote(name: &str) -> Result<String, GmailError> {
    if name.chars().any(|c| c.is_control()) {
        return Err(GmailError::Terminal("Invalid IMAP mailbox name".into()));
    }
    Ok(format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")))
}

fn number(text: &str) -> Result<u32, GmailError> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    text.parse().ok().filter(|n| *n != 0).ok_or_else(invalid)
}

fn split(text: &str) -> (&str, &str) {
    text.split_once(' ').unwrap_or((text, ""))
}

fn validity(text: &str) -> Result<Option<u32>, GmailError> {
    let (code, rest) = split(text);
    if !code.eq_ignore_ascii_case("[UIDVALIDITY") {
        return Ok(None);
    }
    let (uidvalidity, _) = rest.split_once(']').ok_or_else(invalid)?;
    number(uidvalidity).map(Some)
}

// Keep literals separate from text. In particular CRLF, tags, quotes and
// parentheses inside a message can never advance the response parser.
enum Field {
    Text(String),
    Literal(Vec<u8>),
    Open,
    Close,
}

impl Field {
    fn text(&self) -> Result<&str, GmailError> {
        match self {
            Self::Text(s) => Ok(s),
            Self::Literal(bytes) => std::str::from_utf8(bytes).map_err(|_| invalid()),
            _ => Err(invalid()),
        }
    }
}

fn fields(wire: &mut Wire, first: &str) -> Result<Vec<Field>, GmailError> {
    let mut fields = Vec::new();
    let mut continuation;
    let mut rest = first.trim_start();
    while !rest.is_empty() {
        match rest.as_bytes()[0] {
            b'(' | b')' => {
                fields.push(if rest.starts_with('(') { Field::Open } else { Field::Close });
                rest = &rest[1..];
            }
            b'"' => {
                let mut chars = rest[1..].chars();
                let mut value = String::new();
                loop {
                    match chars.next().ok_or_else(invalid)? {
                        '"' => break,
                        '\\' => value.push(chars.next().ok_or_else(invalid)?),
                        c => value.push(c),
                    }
                }
                fields.push(Field::Text(value));
                rest = chars.as_str();
            }
            b'{' => {
                let count = rest[1..].strip_suffix('}').ok_or_else(invalid)?;
                let count = count.strip_suffix('+').unwrap_or(count);
                if !count.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid());
                }
                let data = wire.literal(count.parse().map_err(|_| invalid())?)?;
                fields.push(Field::Literal(data));
                continuation = wire.line()?;
                rest = continuation.trim_start();
            }
            _ => {
                let end = rest.find([' ', '(', ')']).unwrap_or(rest.len());
                fields.push(Field::Text(rest[..end].to_owned()));
                rest = &rest[end..];
            }
        }
        rest = rest.trim_start();
    }
    Ok(fields)
}

type Fields = std::vec::IntoIter<Field>;

fn strings(items: &mut Fields) -> Result<Vec<String>, GmailError> {
    if !matches!(items.next(), Some(Field::Open)) {
        return Err(invalid());
    }
    let mut values = Vec::new();
    for field in items {
        if matches!(field, Field::Close) {
            return Ok(values);
        }
        values.push(field.text()?.to_owned());
    }
    Err(invalid())
}

fn skip_value(items: &mut Fields) -> Result<(), GmailError> {
    let mut depth = 0;
    for field in items {
        match field {
            Field::Open => depth += 1,
            Field::Close if depth == 0 => return Err(invalid()),
            Field::Close => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Ok(());
        }
    }
    Err(invalid())
}

#[derive(Default)]
struct Attributes {
    uid: Option<u32>,
    flags: Option<Vec<String>>,
    labels: Option<Vec<String>>,
    body: Option<Vec<u8>>,
    header: Option<Vec<u8>>,
    preview: Option<Vec<u8>>,
}

impl Attributes {
    fn parse(mut items: Fields) -> Result<Self, GmailError> {
        if !matches!(items.next(), Some(Field::Open)) {
            return Err(invalid());
        }
        let mut out = Self::default();
        loop {
            let item = items.next().ok_or_else(invalid)?;
            if matches!(item, Field::Close) {
                if items.next().is_some() {
                    return Err(invalid());
                }
                return Ok(out);
            }
            match item.text()?.to_ascii_uppercase().as_str() {
                "UID" => out.uid = Some(number(items.next().ok_or_else(invalid)?.text()?)?),
                "FLAGS" => out.flags = Some(strings(&mut items)?),
                "X-GM-LABELS" => out.labels = Some(strings(&mut items)?),
                section @ ("BODY[]" | "BODY[HEADER]" | "BODY[TEXT]<0>" | "BODY[TEXT]") => {
                    let target = match section {
                        "BODY[]" => &mut out.body,
                        "BODY[HEADER]" => &mut out.header,
                        _ => &mut out.preview,
                    };
                    *target = match items.next().ok_or_else(invalid)? {
                        Field::Literal(bytes) => Some(bytes),
                        Field::Text(s) if s.eq_ignore_ascii_case("NIL") => None,
                        Field::Text(s) => Some(s.into_bytes()),
                        _ => return Err(invalid()),
                    };
                }
                _ => skip_value(&mut items)?,
            }
        }
    }
}

#[derive(Default)]
struct Response {
    capabilities: Vec<String>,
    mailboxes: Vec<Mailbox>,
    uidvalidity: Option<u32>,
    search: Option<Vec<u32>>,
    messages: Vec<Attributes>,
    expunged: bool,
}

impl Response {
    fn has(&self, name: &str) -> bool {
        self.capabilities.iter().any(|cap| cap.eq_ignore_ascii_case(name))
    }

    fn update_validity(&mut self, text: &str) -> Result<(), GmailError> {
        if let Some(value) = validity(text)? {
            if self.uidvalidity.replace(value).is_some_and(|prior| value != prior) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    fn untagged(&mut self, wire: &mut Wire, line: &str) -> Result<(), GmailError> {
        let (kind, text) = split(line);
        match kind.to_ascii_uppercase().as_str() {
            "BYE" => return Err(disconnected()),
            "OK" => self.update_validity(text)?,
            "CAPABILITY" => self.capabilities.extend(text.split_ascii_whitespace().map(str::to_owned)),
            "LIST" => {
                let mut items = fields(wire, text)?.into_iter();
                let flags = strings(&mut items)?;
                let _delimiter = items.next().ok_or_else(invalid)?;
                let name = items.next().ok_or_else(invalid)?.text()?.to_owned();
                self.mailboxes.push(Mailbox { name, flags });
            }
            "SEARCH" => {
                let results = self.search.get_or_insert_with(Vec::new);
                for uid in text.split_ascii_whitespace() {
                    results.push(number(uid)?);
                }
            }
            _ if kind.bytes().all(|b| b.is_ascii_digit()) => {
                let (event, rest) = split(text);
                if event.eq_ignore_ascii_case("FETCH") {
                    let items = fields(wire, rest)?;
                    self.messages.push(Attributes::parse(items.into_iter())?);
                } else if event.eq_ignore_ascii_case("EXPUNGE") {
                    // A sequence number cannot identify a deleted UID.
                    self.expunged = true;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Imap {
    pub(super) fn for_client(client: &super::client::GmailClient) -> Result<Self, GmailError> {
        if client.cancelled() {
            return Err(GmailError::Cancelled);
        }
        #[cfg(test)]
        if let Some(endpoint) = &client.imap_fixture {
            return Self::connect_to(endpoint, client.tokens(), client.cancel_token());
        }
        Self::connect(client.tokens(), client.cancel_token())
    }

    pub fn connect(tokens: &TokenManager, cancel: &CancelToken) -> Result<Self, GmailError> {
        Self::connect_to(&ENDPOINT, tokens, cancel)
    }

    fn connect_to(endpoint: &Endpoint, tokens: &TokenManager, cancel: &CancelToken) -> Result<Self, GmailError> {
        authenticate(tokens, cancel, |response| {
            let mut wire = Wire::dial(endpoint, cancel)?.tls(endpoint)?;
            let greeting = wire.line()?;
            let greeting = greeting.strip_prefix("* ").ok_or_else(invalid)?;
            let preauth = match split(greeting).0.to_ascii_uppercase().as_str() {
                "OK" => false,
                "PREAUTH" => true,
                "BYE" => return Err(disconnected().into()),
                _ => return Err(invalid().into()),
            };
            let mut imap = Imap { wire, next_tag: 0, selected: None };
            let capabilities = imap.command("CAPABILITY")?;
            if !preauth {
                if !capabilities.has("AUTH=XOAUTH2") {
                    return Err(GmailError::Terminal("IMAP server did not offer XOAUTH2".into()).into());
                }
                imap.login(response, capabilities.has("SASL-IR"))?;
            }
            Ok(imap)
        })
    }

    fn tag(&mut self) -> String {
        let tag = format!("A{}", self.next_tag);
        self.next_tag += 1;
        tag
    }

    fn login(&mut self, response: &SecretString, initial: bool) -> Result<(), AuthError> {
        let tag = self.tag();
        let data = response.as_str();
        let mut sent = initial;
        let mut rejection = None;
        if initial {
            let command = SecretString::new(format!("{tag} AUTHENTICATE XOAUTH2 {data}\r\n"));
            self.wire.write(command.as_str().as_bytes())?;
        } else {
            self.wire.write(format!("{tag} AUTHENTICATE XOAUTH2\r\n").as_bytes())?;
        }
        loop {
            let line = self.wire.line()?;
            let (prefix, rest) = split(&line);
            match prefix {
                "*" => Response::default().untagged(&mut self.wire, rest)?,
                "+" if rejection.is_some() => return Err(invalid().into()),
                "+" if !sent && rest.is_empty() => {
                    let answer = SecretString::new(format!("{data}\r\n"));
                    self.wire.write(answer.as_str().as_bytes())?;
                    sent = true;
                }
                "+" => {
                    rejection = Some(challenge(rest));
                    self.wire.write(b"\r\n")?;
                }
                _ if prefix == tag => {
                    return match split(rest).0.to_ascii_uppercase().as_str() {
                        "OK" if sent && rejection.is_none() => Ok(()),
                        "NO" | "BAD" => Err(rejection.unwrap_or(AuthError::Refused)),
                        _ => Err(invalid().into()),
                    };
                }
                _ => return Err(invalid().into()),
            }
        }
    }

    fn command(&mut self, command: &str) -> Result<Response, GmailError> {
        let tag = self.tag();
        self.wire.write(format!("{tag} {command}\r\n").as_bytes())?;
        let mut response = Response::default();
        loop {
            let line = self.wire.line()?;
            let (prefix, rest) = split(&line);
            let (status, text) = split(rest);
            if prefix == "*" {
                if command == "LOGOUT" && status.eq_ignore_ascii_case("BYE") {
                    continue;
                }
                response.untagged(&mut self.wire, rest)?;
            } else if prefix != tag {
                return Err(invalid());
            } else if status.eq_ignore_ascii_case("OK") {
                response.update_validity(text)?;
            }
            if let (Some(validity), Some(current)) = (response.uidvalidity, self.selected) {
                if validity != current {
                    self.selected = None;
                    return Err(GmailError::Unavailable("IMAP mailbox changed. Sync again.".into()));
                }
            }
            if prefix == "*" {
                continue;
            }
            return match status.to_ascii_uppercase().as_str() {
                "OK" => Ok(response),
                "NO" => Err(GmailError::Terminal("IMAP command refused".into())),
                "BAD" => Err(GmailError::Protocol("Unsupported IMAP command".into())),
                _ => Err(invalid()),
            };
        }
    }

    pub fn list(&mut self) -> Result<Vec<Mailbox>, GmailError> {
        Ok(self.command("LIST \"\" \"*\"")?.mailboxes)
    }

    /// The caller compares this with the persisted namespace before using
    /// any saved UID, including when reconnecting for a mutation.
    pub fn select(&mut self, mailbox: &str) -> Result<u32, GmailError> {
        self.selected = None;
        let response = self.command(&format!("SELECT {}", quote(mailbox)?))?;
        let validity = response.uidvalidity.ok_or_else(invalid)?;
        self.selected = Some(validity);
        Ok(validity)
    }

    fn require_selection(&self) -> Result<(), GmailError> {
        self.selected.map(|_| ()).ok_or_else(invalid)
    }

    pub fn search(&mut self, after_uid: u32) -> Result<Vec<u32>, GmailError> {
        self.require_selection()?;
        let query = match after_uid {
            0 => "UID SEARCH ALL".into(),
            u32::MAX => return Ok(Vec::new()),
            _ => format!("UID SEARCH UID {}:*", after_uid + 1),
        };
        let mut uids = self.search_uids(&query)?;
        // IMAP ranges are inclusive in either direction. A:* can return
        // the highest existing UID when A is past the end.
        uids.retain(|uid| *uid > after_uid);
        Ok(uids)
    }

    fn search_uids(&mut self, command: &str) -> Result<Vec<u32>, GmailError> {
        self.require_selection()?;
        let mut uids = self.command(command)?.search.ok_or_else(invalid)?;
        uids.sort_unstable();
        uids.dedup();
        Ok(uids)
    }

    // The scanner and bookkeeping supply UTC bounds with a day of padding.
    // IMAP compares calendar days, so round outwards at either edge.
    pub(super) fn search_range(&mut self, after: Option<i64>, before: Option<i64>, query: &str) -> Result<Vec<u32>, GmailError> {
        let mut command = String::from("UID SEARCH");
        for (verb, bound) in [("SINCE", after), ("BEFORE", before)] {
            let Some(secs) = bound else { continue };
            let days = secs.div_euclid(86400) + i64::from(verb == "BEFORE" && secs.rem_euclid(86400) != 0);
            let day = i32::try_from(days).map_err(|_| invalid())?;
            let (year, month, day) = makepad_civil_time::to_ymd(day);
            if !(1..=9999).contains(&year) { return Err(invalid()); }
            let month = makepad_civil_time::MONTH_ABBR[month as usize - 1];
            command.push_str(&format!(" {verb} {day:02}-{month}-{year:04}"));
        }
        if !query.is_empty() {
            command.push_str(&format!(" X-GM-RAW {}", quote(query)?));
        }
        if command == "UID SEARCH" { command.push_str(" ALL"); }
        self.search_uids(&command)
    }

    pub fn search_flags(&mut self) -> Result<Vec<(u32, Vec<String>, Vec<String>)>, GmailError> {
        self.require_selection()?;
        let response = self.command("UID FETCH 1:* (UID FLAGS X-GM-LABELS)")?;
        if response.expunged {
            return Err(GmailError::Unavailable("Mailbox changed during IMAP inventory. Sync again.".into()));
        }
        let mut states = Vec::new();
        for entry in response.messages {
            if let (Some(uid), Some(flags), Some(labels)) = (entry.uid, entry.flags, entry.labels) {
                states.push((uid, flags, labels));
            }
        }
        Ok(states)
    }

    pub fn fetch(&mut self, uid: u32) -> Result<Option<Fetch>, GmailError> {
        self.fetch_parts(uid, false)
    }

    pub(super) fn fetch_preview(&mut self, uid: u32) -> Result<Option<Fetch>, GmailError> {
        self.fetch_parts(uid, true)
    }

    fn fetch_parts(&mut self, uid: u32, preview: bool) -> Result<Option<Fetch>, GmailError> {
        self.require_selection()?;
        if uid == 0 { return Err(invalid()); }
        let parts = if preview { "BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.2048>" } else { "BODY.PEEK[]" };
        let command = format!("UID FETCH {uid} (UID FLAGS X-GM-LABELS {parts})");
        let response = self.command(&command)?;
        let mut incomplete = false;
        for entry in response.messages {
            if entry.uid == Some(uid) {
                let body = if preview {
                    entry.header.map(|mut header| {
                        if let Some(text) = entry.preview { header.extend(text); }
                        header
                    })
                } else {
                    entry.body
                };
                if let Some(body) = body {
                    return Ok(Some(Fetch {
                        uid,
                        body,
                        labels: entry.labels.ok_or_else(invalid)?,
                        flags: entry.flags.ok_or_else(invalid)?,
                    }));
                }
                incomplete = true;
            } else if entry.body.is_some() || entry.header.is_some() || entry.preview.is_some() {
                return Err(invalid());
            }
        }
        // A flag update for the target without the requested body cannot
        // justify removing a previously indexed message.
        if incomplete {
            return Err(invalid());
        }
        Ok(None)
    }

    pub fn modify(&mut self, uid: u32, op: MailMutation) -> Result<(), GmailError> {
        self.require_selection()?;
        if uid == 0 { return Err(invalid()); }
        let operation = match op {
            MailMutation::SetUnread(true) => "-FLAGS.SILENT (\\Seen)",
            MailMutation::SetUnread(false) => "+FLAGS.SILENT (\\Seen)",
            MailMutation::SetStarred(true) => "+FLAGS.SILENT (\\Flagged)",
            MailMutation::SetStarred(false) => "-FLAGS.SILENT (\\Flagged)",
            MailMutation::Archive => "-X-GM-LABELS.SILENT (\\Inbox)",
            MailMutation::Junk => "+X-GM-LABELS.SILENT (\\Spam)",
            MailMutation::Trash => "+X-GM-LABELS.SILENT (\\Trash)",
        };
        self.command(&format!("UID STORE {uid} {operation}"))?;
        Ok(())
    }

    pub fn logout(&mut self) -> Result<(), GmailError> {
        self.selected = None;
        self.command("LOGOUT")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gmail::xoauth2::mock::*;

    fn connect(script: impl FnOnce(Peer) + Send + 'static) -> (Result<Imap, GmailError>, std::thread::JoinHandle<()>) {
        let (endpoint, worker) = server(ENDPOINT, script);
        let login = Imap::connect_to(&endpoint, &tokens(), &CancelToken::new());
        (login, worker)
    }

    fn initial_auth<S: std::io::Read + std::io::Write>(peer: &mut Peer<S>) {
        peer.reply("* OK ready\r\n");
        peer.expect("A0 CAPABILITY\r\n");
        peer.reply("* CAPABILITY IMAP4rev1 X-GM-EXT-1 SASL-IR AUTH=XOAUTH2\r\nA0 OK capabilities\r\n");
        peer.expect(&format!("A1 AUTHENTICATE XOAUTH2 {RESPONSE}\r\n"));
    }

    #[test]
    fn implicit_tls_sasl_ir_select_search_fragmented_fetch_and_store() {
        const MIME: &[u8] = b"Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n)\r\nA6 OK fake\r\n\xff\0\r\n--b--\r\n";
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("* OK updated\r\nA1 OK auth\r\n");
            peer.expect("A2 LIST \"\" \"*\"\r\n");
            peer.reply("* LIST (\\All \\HasNoChildren) \"/\" \"All Mail\"\r\n* LIST () \"/\" {5}\r\nINBOX\r\nA2 OK list\r\n");
            peer.expect("A3 SELECT \"All Mail\"\r\n");
            peer.reply("* 2 EXISTS\r\n* OK [UIDVALIDITY 333] stable\r\nA3 OK selected\r\n");
            peer.expect("A4 UID SEARCH ALL\r\n");
            peer.reply("* SEARCH 55 77\r\nA4 OK searched\r\n");
            peer.expect("A5 UID FETCH 1:* (UID FLAGS X-GM-LABELS)\r\n");
            peer.reply(concat!(
                "* 1 FETCH (UID 55 FLAGS (\\Seen) X-GM-LABELS (\\Inbox \"a b\"))\r\n",
                "* 2 FETCH (X-GM-LABELS (\\Sent) FLAGS () UID 77)\r\n",
                "A5 OK flags\r\n",
            ));
            peer.expect("A6 UID FETCH 77 (UID FLAGS X-GM-LABELS BODY.PEEK[])\r\n");
            peer.reply("* 1 EXPUNGE\r\n* 1 FETCH (FLAGS (\\Seen))\r\n");
            peer.reply(format!("* 1 FETCH (X-GM-LABELS (\\Sent \"A (B)\") BODY[] {{{}}}\r\n", MIME.len()));
            for fragment in MIME.chunks(7) {
                peer.reply(fragment);
            }
            peer.reply(" UID 77 FLAGS (\\Flagged))\r\nA6 OK fetched\r\n");
            peer.expect("A7 UID STORE 77 +FLAGS.SILENT (\\Seen)\r\n");
            peer.reply("A7 OK stored\r\n");
            peer.expect("A8 UID FETCH 55 (UID FLAGS X-GM-LABELS BODY.PEEK[])\r\n");
            peer.reply("A8 OK deleted\r\n");
            peer.expect("A9 UID SEARCH UID 78:*\r\n");
            peer.reply("* SEARCH 77\r\nA9 OK search\r\n");
            peer.expect("A10 SELECT \"All Mail\"\r\n");
            peer.reply("* OK [UIDVALIDITY 444] changed\r\nA10 OK selected\r\n");
            peer.expect("A11 LOGOUT\r\n");
            peer.reply("* BYE closing\r\nA11 OK logout\r\n");
        });
        let mut imap = login.unwrap();
        let list = imap.list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "All Mail");
        assert_eq!(list[0].flags, ["\\All", "\\HasNoChildren"]);
        assert_eq!(list[1].name, "INBOX");
        assert_eq!(imap.select(&list[0].name).unwrap(), 333);
        assert_eq!(imap.search(0).unwrap(), [55, 77]);
        let states = imap.search_flags().unwrap();
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].0, 55);
        assert_eq!(states[0].1, ["\\Seen"]);
        assert_eq!(states[0].2, ["\\Inbox", "a b"]);
        let mail = imap.fetch(77).unwrap().unwrap();
        assert_eq!(mail.uid, 77);
        assert_eq!(mail.body, MIME);
        assert_eq!(mail.labels, ["\\Sent", "A (B)"]);
        assert_eq!(mail.flags, ["\\Flagged"]);
        imap.modify(77, MailMutation::SetUnread(false)).unwrap();
        assert!(imap.fetch(55).unwrap().is_none());
        assert!(imap.search(77).unwrap().is_empty());
        assert_eq!(imap.select("All Mail").unwrap(), 444);
        imap.logout().unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn continuation_auth_and_changed_namespace() {
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            peer.reply("* OK ready\r\n");
            peer.expect("A0 CAPABILITY\r\n");
            peer.reply("* CAPABILITY IMAP4rev1 AUTH=XOAUTH2\r\nA0 OK caps\r\n");
            peer.expect("A1 AUTHENTICATE XOAUTH2\r\n");
            peer.reply("+ \r\n");
            peer.expect(&format!("{RESPONSE}\r\n"));
            peer.reply("A1 OK auth\r\n");
            peer.expect("A2 SELECT \"INBOX\"\r\n");
            peer.reply("* OK [UIDVALIDITY 12] ok\r\nA2 OK selected\r\n");
            peer.expect("A3 UID SEARCH ALL\r\n");
            peer.reply("* OK [UIDVALIDITY 13] changed\r\nA3 OK search\r\n");
        });
        let mut imap = login.unwrap();
        assert!(imap.select("INBOX\r\nLOGOUT").is_err());
        assert_eq!(imap.select("INBOX").unwrap(), 12);
        assert!(imap.search(0).is_err());
        assert!(imap.fetch(1).is_err());
        worker.join().unwrap();
    }

    #[test]
    fn error_challenge_consumes_tagged_failure() {
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply(format!("+ {FORBIDDEN}\r\n"));
            peer.expect("\r\n");
            peer.reply("A1 NO fake-access\r\n");
            peer.closed();
        });
        let Err(GmailError::AuthRequired(message)) = login else { panic!() };
        assert!(!message.contains("fake-access") && !message.contains(FORBIDDEN));
        worker.join().unwrap();
    }

    #[test]
    fn mismatched_auth_tag_cannot_authorize() {
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("A2 OK wrong tag\r\n");
            peer.closed();
        });
        assert!(matches!(login, Err(GmailError::Protocol(_))));
        worker.join().unwrap();
    }

    #[test]
    fn preauth_never_sends_bearer_and_expunged_inventory_is_incomplete() {
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            peer.reply("* PREAUTH already signed in\r\n");
            peer.expect("A0 CAPABILITY\r\n");
            peer.reply("* CAPABILITY IMAP4rev1\r\nA0 OK caps\r\n");
            peer.expect("A1 SELECT \"INBOX\"\r\n");
            peer.reply("A1 OK [UIDVALIDITY 2] selected\r\n");
            peer.expect("A2 UID FETCH 1:* (UID FLAGS X-GM-LABELS)\r\n");
            peer.reply("* 2 EXPUNGE\r\nA2 OK fetch\r\n");
            peer.expect("A3 UID FETCH 9 (UID FLAGS X-GM-LABELS BODY.PEEK[])\r\n");
            peer.reply("* 1 FETCH (UID 9 FLAGS () BODY[] NIL)\r\nA3 OK fetch\r\n");
        });
        let mut imap = login.unwrap();
        assert_eq!(imap.select("INBOX").unwrap(), 2);
        assert!(matches!(imap.search_flags(), Err(GmailError::Unavailable(_))));
        assert!(matches!(imap.fetch(9), Err(GmailError::Protocol(_))));
        worker.join().unwrap();
    }

    #[test]
    fn bye_before_greeting() {
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            peer.reply("* BYE offline\r\n");
            peer.closed();
        });
        assert!(matches!(login, Err(GmailError::Unavailable(_))));
        worker.join().unwrap();
    }

    #[test]
    fn refuse_plain_auth_fallback() {
        let (login, worker) = connect(|peer| {
            let mut peer = peer.tls();
            peer.reply("* OK ready\r\n");
            peer.expect("A0 CAPABILITY\r\n");
            peer.reply("* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\nA0 OK caps\r\n");
            peer.closed();
        });
        assert!(matches!(login, Err(GmailError::Terminal(_))));
        worker.join().unwrap();
    }

    #[test]
    fn cancel_during_literal() {
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let (endpoint, worker) = server(ENDPOINT, move |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("A1 OK auth\r\n");
            peer.expect("A2 SELECT \"INBOX\"\r\n");
            peer.reply("* OK [UIDVALIDITY 2] ok\r\nA2 OK selected\r\n");
            peer.expect("A3 UID FETCH 7 (UID FLAGS X-GM-LABELS BODY.PEEK[])\r\n");
            peer.reply("* 1 FETCH (UID 7 BODY[] {1000000000}\r\npartial");
            stop.cancel();
            peer.closed();
        });
        let mut imap = Imap::connect_to(&endpoint, &tokens(), &cancel).unwrap();
        assert_eq!(imap.select("INBOX").unwrap(), 2);
        assert!(matches!(imap.fetch(7), Err(GmailError::Cancelled)));
        drop(imap);
        worker.join().unwrap();
    }
}
