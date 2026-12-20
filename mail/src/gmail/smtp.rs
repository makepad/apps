//! One SMTP submission per session, with a single commit point at the
//! DATA terminator. Lost acknowledgement cannot safely be retried.
use super::{
    oauth::TokenManager,
    xoauth2::{authenticate, challenge, AuthError, Endpoint, Wire},
    GmailError,
};
use crate::{contacts::validate_email_addr, credentials::SecretString, source::SendOutcome};
use makepad_network::blocking_http::CancelToken;
use std::io::{Read, Write};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Implicit,
    StartTls,
}

impl Mode {
    fn endpoint(self) -> Endpoint {
        Endpoint::new("smtp.gmail.com", match self {
            Self::Implicit => 465,
            Self::StartTls => 587,
        })
    }
}

/// A reply may contain multiple lines. A new status code cannot terminate
/// an earlier continuation.
struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn read<S: Read + Write>(wire: &mut Wire<S>) -> Result<Self, GmailError> {
        let malformed = || GmailError::Protocol("Malformed SMTP reply".into());
        let mut code = None;
        let mut lines = Vec::new();
        loop {
            let line = wire.line()?;
            let digits = line.get(..3).ok_or_else(malformed)?;
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(malformed());
            }
            let status = digits.parse::<u16>().map_err(|_| malformed())?;
            if *code.get_or_insert(status) != status {
                return Err(malformed());
            }
            let more = match line.as_bytes().get(3) {
                Some(b'-') => true,
                None | Some(b' ') => false,
                _ => return Err(malformed()),
            };
            lines.push(line.get(4..).unwrap_or_default().to_owned());
            if !more {
                return Ok(Self { code: status, lines });
            }
        }
    }

    fn expect(self, wanted: u16) -> Result<Self, GmailError> {
        if self.code == wanted {
            Ok(self)
        } else {
            Err(smtp_error(self.code))
        }
    }
}

fn smtp_error(code: u16) -> GmailError {
    let message = format!("SMTP server returned {code}");
    match code {
        400..=499 => GmailError::Unavailable(message),
        500..=599 => GmailError::Terminal(message),
        _ => GmailError::Protocol(message),
    }
}

#[derive(Default)]
struct Capabilities {
    starttls: bool,
    xoauth2: bool,
    size: Option<u64>,
}

fn ehlo<S: Read + Write>(wire: &mut Wire<S>) -> Result<Capabilities, GmailError> {
    wire.write(b"EHLO [127.0.0.1]\r\n")?;
    let reply = Reply::read(wire)?.expect(250)?;
    let mut caps = Capabilities::default();
    for line in reply.lines.iter().skip(1) {
        let mut words = line.split_ascii_whitespace();
        let Some(name) = words.next() else { continue };
        if name.eq_ignore_ascii_case("STARTTLS") {
            caps.starttls = true;
        } else if name.eq_ignore_ascii_case("AUTH") {
            caps.xoauth2 |= words.any(|w| w.eq_ignore_ascii_case("XOAUTH2"));
        } else if name.eq_ignore_ascii_case("SIZE") {
            caps.size = Some(words.next().and_then(|s| s.parse().ok()).unwrap_or(0));
        }
    }
    Ok(caps)
}

// The type of wire here requires a completed TLS handshake.
fn auth(wire: &mut Wire, response: &SecretString) -> Result<(), AuthError> {
    let encoded = response.as_str();
    // RFC 4954: omit an initial response that exceeds the command limit.
    let initial = encoded.len() + b"AUTH XOAUTH2 \r\n".len() <= 512;
    let mut reply = if initial {
        let command = SecretString::new(format!("AUTH XOAUTH2 {encoded}\r\n"));
        wire.write(command.as_str().as_bytes())?;
        Reply::read(wire)?
    } else {
        wire.write(b"AUTH XOAUTH2\r\n")?;
        let prompt = Reply::read(wire)?;
        if prompt.code == 334 && prompt.lines.len() == 1 && prompt.lines[0].is_empty() {
            let line = SecretString::new(format!("{encoded}\r\n"));
            wire.write(line.as_str().as_bytes())?;
            Reply::read(wire)?
        } else if prompt.code == 235 {
            return Err(AuthError::Refused);
        } else {
            prompt
        }
    };
    if reply.code == 235 {
        return Ok(());
    }
    let mut error = AuthError::Refused;
    if reply.code == 334 {
        if reply.lines.len() == 1 {
            error = challenge(&reply.lines[0]);
        }
        wire.write(b"\r\n")?;
        reply = Reply::read(wire)?;
    }
    if reply.code == 535 {
        Err(error)
    } else {
        Err(smtp_error(reply.code).into())
    }
}

fn login(
    endpoint: &Endpoint,
    mode: Mode,
    cancel: &CancelToken,
    response: &SecretString,
) -> Result<(Wire, Capabilities), AuthError> {
    let mut plain = Wire::dial(endpoint, cancel)?;
    if mode == Mode::StartTls {
        Reply::read(&mut plain)?.expect(220)?;
        if !ehlo(&mut plain)?.starttls {
            return Err(GmailError::Terminal("SMTP server did not offer STARTTLS".into()).into());
        }
        plain.write(b"STARTTLS\r\n")?;
        Reply::read(&mut plain)?.expect(220)?;
    }
    let mut wire = plain.tls(endpoint)?;
    if mode == Mode::Implicit {
        Reply::read(&mut wire)?.expect(220)?;
    }
    let caps = ehlo(&mut wire)?;
    if !caps.xoauth2 {
        return Err(GmailError::Terminal("SMTP server did not offer XOAUTH2 after TLS".into()).into());
    }
    auth(&mut wire, response)?;
    Ok((wire, caps))
}

/// Normalize bare CR and LF without adding an extra line after a terminal
/// CRLF. Count SIZE before transparency and the SMTP terminator.
fn frame(mime: &[u8]) -> Result<(Vec<u8>, u64), GmailError> {
    let mut bytes = Vec::with_capacity(mime.len());
    let mut rest = mime;
    let mut size = 0;
    let mut headers = true;
    while !rest.is_empty() {
        let n = rest.iter().position(|&b| matches!(b, b'\r' | b'\n')).unwrap_or(rest.len());
        let line = &rest[..n];
        if headers && line.split(|&b| b == b':').next().is_some_and(|field| {
            let name = field.trim_ascii();
            name.eq_ignore_ascii_case(b"Bcc") || name.eq_ignore_ascii_case(b"Resent-Bcc")
        }) {
            return Err(GmailError::Terminal("Blind recipients may appear only in the SMTP envelope".into()));
        }
        if line.len() > 998 || line.contains(&0) {
            return Err(GmailError::Terminal("Encode binary or overlong MIME lines before submitting".into()));
        }
        headers &= !line.is_empty();
        if line.first() == Some(&b'.') {
            bytes.push(b'.');
        }
        bytes.extend_from_slice(line);
        bytes.extend_from_slice(b"\r\n");
        size += n as u64 + 2;
        rest = &rest[n..];
        if !rest.is_empty() {
            rest = &rest[if rest.starts_with(b"\r\n") { 2 } else { 1 }..];
        }
    }
    Ok((bytes, size))
}

fn submit(
    wire: &mut Wire,
    caps: Capabilities,
    from: &str,
    recipients: &[String],
    data: &[u8],
    size: u64,
) -> Result<SendOutcome, GmailError> {
    let param = match caps.size {
        Some(limit) if limit != 0 && size > limit => return Err(GmailError::Terminal("Message exceeds the server's SIZE limit".into())),
        Some(_) => format!(" SIZE={size}"),
        None => String::new(),
    };
    wire.write(format!("MAIL FROM:<{from}>{param}\r\n").as_bytes())?;
    Reply::read(wire)?.expect(250)?;
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for recipient in recipients {
        wire.write(format!("RCPT TO:<{recipient}>\r\n").as_bytes())?;
        match Reply::read(wire)?.code {
            250..=252 => accepted.push(recipient.clone()),
            421 => return Err(smtp_error(421)),
            400..=599 => rejected.push(recipient.clone()),
            code => return Err(smtp_error(code)),
        }
    }
    if accepted.is_empty() {
        return Ok(SendOutcome::Refused("SMTP refused every recipient".into()));
    }
    wire.write(b"DATA\r\n")?;
    Reply::read(wire)?.expect(354)?;
    wire.write(data)?;
    let result = wire.write(b".\r\n").and_then(|_| Reply::read(wire));
    Ok(match result.map(|reply| reply.code) {
        Ok(250) => SendOutcome::Accepted { key: None, accepted, rejected },
        Ok(code @ 400..=599) => SendOutcome::Refused(smtp_error(code).to_string()),
        _ => SendOutcome::Uncertain("SMTP acknowledgement lost. Check Sent before retrying.".into()),
    })
}

/// Recipients are validated envelope addr-specs, independent of the visible
/// To and Cc headers. The MIME composer supplies a stable Message-ID.
pub fn send(
    tokens: &TokenManager,
    cancel: &CancelToken,
    mode: Mode,
    recipients: &[String],
    mime: &[u8],
) -> SendOutcome {
    send_to(&mode.endpoint(), tokens, cancel, mode, recipients, mime)
}

fn send_to(
    endpoint: &Endpoint,
    tokens: &TokenManager,
    cancel: &CancelToken,
    mode: Mode,
    recipients: &[String],
    mime: &[u8],
) -> SendOutcome {
    if recipients.is_empty() || recipients.iter().any(|addr| addr.trim() != addr || validate_email_addr(addr).is_none()) {
        return SendOutcome::Refused("Provide valid ASCII recipient addresses".into());
    }
    let (data, size) = match frame(mime) {
        Ok(frame) => frame,
        Err(e) => return SendOutcome::Refused(e.to_string()),
    };
    let (mut wire, caps) = match authenticate(tokens, cancel, |response| login(endpoint, mode, cancel, response)) {
        Ok(session) => session,
        Err(e) => return SendOutcome::Refused(e.to_string()),
    };
    let result = submit(&mut wire, caps, tokens.email(), recipients, &data, size);
    // Never send QUIT if the server might still be reading DATA.
    if matches!(&result, Ok(SendOutcome::Accepted { .. } | SendOutcome::Refused(_))) {
        let _ = wire.write(b"QUIT\r\n").and_then(|_| Reply::read(&mut wire)?.expect(221));
    }
    result.unwrap_or_else(|e| SendOutcome::Refused(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gmail::{oauth::FULL_MAIL_SCOPE, xoauth2::mock::*},
        mime,
        source::{MailAttachment, OutgoingMessage},
    };

    const HELLO: &str = "EHLO [127.0.0.1]\r\n";
    const SECURE: &str = "250-test\r\n250-PIPELINING\r\n250 AUTH PLAIN XOAUTH2\r\n";
    const RECIPIENT: &str = "b@example.test";

    fn run(mode: Mode, script: impl FnOnce(Peer) + Send + 'static) -> SendOutcome {
        let (endpoint, worker) = server(mode.endpoint(), script);
        let result = send_to(&endpoint, &tokens(), &CancelToken::new(), mode, &[RECIPIENT.into()], b"h: v\r\n\r\nbody");
        worker.join().unwrap();
        result
    }

    fn initial_auth<S: Read + Write>(peer: &mut Peer<S>) {
        peer.reply("220 ready\r\n");
        peer.expect(HELLO);
        peer.reply(SECURE);
        peer.expect(&format!("AUTH XOAUTH2 {RESPONSE}\r\n"));
    }

    fn starttls(peer: &mut Peer) {
        peer.reply("220 ready\r\n");
        peer.expect(HELLO);
        peer.reply("250-test\r\n250-AUTH XOAUTH2\r\n250 STARTTLS\r\n");
        peer.expect("STARTTLS\r\n");
        peer.reply("220 proceed\r\n");
    }

    #[test]
    fn implicit_tls_ordered_partial_acceptance_and_single_terminator() {
        let (endpoint, worker) = server(Mode::Implicit.endpoint(), |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("235 welcome\r\n");
            peer.expect("MAIL FROM:<a@example.test>\r\n");
            peer.reply("250 sender\r\n");
            peer.expect("RCPT TO:<b@example.test>\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("RCPT TO:<c@example.test>\r\n");
            peer.reply("550 refused\r\n");
            peer.expect("DATA\r\n");
            peer.reply("354 continue\r\n");
            peer.expect("Subject: dots\r\n\r\n..\r\n...abc\r\nend\r\n.\r\n");
            peer.reply("250 queued\r\n");
            peer.expect("QUIT\r\n");
            peer.reply("221 bye\r\n");
        });
        let result = send_to(&endpoint, &tokens(), &CancelToken::new(), Mode::Implicit,
            &[RECIPIENT.into(), "c@example.test".into()], b"Subject: dots\n\n.\r\n..abc\rend");
        worker.join().unwrap();
        assert_eq!(result, SendOutcome::Accepted {
            key: None, accepted: vec![RECIPIENT.into()], rejected: vec!["c@example.test".into()],
        });
    }

    #[test]
    fn starttls_re_ehlo_challenge_first_and_size() {
        let token = "x".repeat(400);
        let manager = manager(&token, FULL_MAIL_SCOPE, "");
        let (endpoint, worker) = server(Mode::StartTls.endpoint(), move |mut peer| {
            starttls(&mut peer);
            let mut peer = peer.tls();
            peer.expect(HELLO);
            peer.reply("250-test\r\n250-SIZE 20000\r\n250 AUTH XOAUTH2\r\n");
            peer.expect("AUTH XOAUTH2\r\n");
            peer.reply("334 \r\n");
            let raw = format!("user={EMAIL}\x01auth=Bearer {token}\x01\x01");
            let encoded = makepad_base64::base64_encode(raw.as_bytes(), &makepad_base64::BASE64_STANDARD);
            peer.expect(&format!("{}\r\n", String::from_utf8(encoded).unwrap()));
            peer.reply("235 ok\r\n");
            peer.expect("MAIL FROM:<a@example.test> SIZE=14\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("RCPT TO:<b@example.test>\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("DATA\r\n");
            peer.reply("354 send\r\n");
            peer.expect("h: v\r\n\r\nbody\r\n.\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("QUIT\r\n");
            peer.reply("221 bye\r\n");
        });
        let result = send_to(&endpoint, &manager, &CancelToken::new(), Mode::StartTls,
            &[RECIPIENT.into()], b"h: v\r\n\r\nbody\r\n");
        worker.join().unwrap();
        assert!(matches!(result, SendOutcome::Accepted { key: None, .. }));
    }

    #[test]
    fn refuse_cleartext_and_drop_pre_tls_capabilities() {
        let missing = run(Mode::StartTls, |mut peer| {
            peer.reply("220 hello\r\n");
            peer.expect(HELLO);
            peer.reply("250-test\r\n250 AUTH XOAUTH2\r\n");
            peer.closed();
        });
        assert!(matches!(missing, SendOutcome::Refused(_)));
        let dropped = run(Mode::StartTls, |mut peer| {
            starttls(&mut peer);
            let mut peer = peer.tls();
            peer.expect(HELLO);
            peer.reply("250-test\r\n250 AUTH PLAIN LOGIN\r\n");
            peer.closed();
        });
        assert!(matches!(dropped, SendOutcome::Refused(_)));
    }

    #[test]
    fn finish_error_challenge_and_never_echo_diagnostics() {
        let result = run(Mode::Implicit, |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply(format!("334 {FORBIDDEN}\r\n"));
            peer.expect("\r\n");
            peer.reply("535 fake-access\r\n");
            peer.closed();
        });
        let SendOutcome::Refused(text) = result else { panic!() };
        assert!(!text.contains("fake-access") && !text.contains(FORBIDDEN) && !text.contains(RESPONSE));
    }

    #[test]
    fn stale_challenge_is_drained_before_one_fresh_login() {
        use crate::gmail::testutil::{MockResponse, MockServer};
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        let finished = Arc::new(AtomicBool::new(false));
        let observed = finished.clone();
        let token = MockServer::start(move |_| {
            assert!(observed.load(Ordering::Acquire));
            MockResponse::json(200, r#"{"access_token":"new","token_type":"Bearer"}"#)
        });
        let manager = manager("fake-access", FULL_MAIL_SCOPE, &token.url);
        let (first, old) = server(Mode::Implicit.endpoint(), move |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply(format!("334 {STALE}\r\n"));
            peer.expect("\r\n");
            finished.store(true, Ordering::Release);
            peer.reply("535 refused\r\n");
            peer.closed();
        });
        let (second, fresh) = server(Mode::Implicit.endpoint(), |peer| {
            let mut peer = peer.tls();
            peer.reply("220 ready\r\n");
            peer.expect(HELLO);
            peer.reply(SECURE);
            peer.expect("AUTH XOAUTH2 dXNlcj1hQGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciBuZXcBAQ==\r\n");
            peer.reply("235 welcome\r\n");
            peer.closed();
        });
        let mut endpoints = [&first, &second].into_iter();
        let cancel = CancelToken::new();
        let session = authenticate(&manager, &cancel, |response| {
            login(endpoints.next().unwrap(), Mode::Implicit, &cancel, response)
        }).unwrap();
        drop(session);
        assert_eq!(token.requests().len(), 1);
        old.join().unwrap();
        fresh.join().unwrap();
    }

    #[test]
    fn temporary_auth_failure() {
        let result = run(Mode::Implicit, |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("454 temporary failure\r\n");
            peer.closed();
        });
        assert!(matches!(result, SendOutcome::Refused(text) if text.contains("454")));
    }

    #[test]
    fn all_recipients_refused_no_data() {
        let result = run(Mode::Implicit, |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("235 welcome\r\n");
            peer.expect("MAIL FROM:<a@example.test>\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("RCPT TO:<b@example.test>\r\n");
            peer.reply("450 unavailable\r\n");
            peer.expect("QUIT\r\n");
            peer.reply("221 bye\r\n");
        });
        assert!(matches!(result, SendOutcome::Refused(_)));
    }

    #[test]
    fn lost_final_reply_is_uncertain() {
        let result = run(Mode::Implicit, |peer| {
            let mut peer = peer.tls();
            initial_auth(&mut peer);
            peer.reply("235 welcome\r\n");
            peer.expect("MAIL FROM:<a@example.test>\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("RCPT TO:<b@example.test>\r\n");
            peer.reply("250 ok\r\n");
            peer.expect("DATA\r\n");
            peer.reply("354 go\r\n");
            peer.expect("h: v\r\n\r\nbody\r\n.\r\n");
        });
        assert!(matches!(result, SendOutcome::Uncertain(_)));
    }

    #[test]
    fn blind_envelope_and_mime_integrity() {
        let draft = OutgoingMessage {
            message_id: "<test@example.test>".into(),
            from: EMAIL.into(), to: "José <b@example.test>".into(), bcc: "hidden@example.test".into(),
            attachments: vec![
                MailAttachment { name: "binary.dat".into(), bytes: vec![0, 13, 10, 255] },
                MailAttachment { name: "empty.dat".into(), bytes: vec![] },
            ],
            ..Default::default()
        };
        let recipients = draft.recipients().unwrap();
        assert_eq!(recipients, [RECIPIENT, "hidden@example.test"]);
        let mime = mime::build_rfc5322_message(&draft).unwrap();
        let (wire, size) = frame(&mime).unwrap();
        assert_eq!(wire, mime);
        assert_eq!(size, mime.len() as u64);
        assert!(!std::str::from_utf8(&mime).unwrap().contains("hidden@"));
        assert!(frame(b"Bcc: hidden@example.test\r\n\r\nbody").is_err());
        assert!(matches!(send(&tokens(), &CancelToken::new(), Mode::Implicit, &["é@example.test".into()], &mime),
            SendOutcome::Refused(reason) if reason.contains("ASCII")));
    }
}
