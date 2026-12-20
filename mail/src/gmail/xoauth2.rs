//! Shared authenticated mail sessions. Only an authentication exchange can
//! be replayed, and only after the server finishes rejecting the old token.
use super::{oauth::{TokenManager, FULL_MAIL_SCOPE}, GmailError};
use crate::{contacts::validate_email_addr, credentials::SecretString};
use makepad_base64::{base64_decode, base64_encode, BASE64_STANDARD};
use makepad_network::blocking_http::CancelToken;
use makepad_os_net::tls13::{TlsClientConfig, TlsStream};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

fn payload(email: &str, token: &SecretString) -> Result<SecretString, GmailError> {
    if email.trim() != email || validate_email_addr(email).is_none() {
        return Err(GmailError::AuthRequired("Verify the account address again".into()));
    }
    if token.is_empty() || !token.as_str().bytes().all(|b| b.is_ascii_graphic()) {
        return Err(GmailError::AuthRequired("Invalid access token".into()));
    }
    let plain = SecretString::new(format!("user={email}\x01auth=Bearer {}\x01\x01", token.as_str()));
    let encoded = base64_encode(plain.as_str().as_bytes(), &BASE64_STANDARD);
    Ok(SecretString::new(String::from_utf8(encoded).expect("ASCII base64")))
}

#[derive(Debug)]
pub(super) enum AuthError {
    Stale,
    Refused,
    Other(GmailError),
}

impl From<GmailError> for AuthError {
    fn from(error: GmailError) -> Self {
        Self::Other(error)
    }
}

/// Never return arbitrary server text, even the scope or error description.
pub(super) fn challenge(encoded: &str) -> AuthError {
    let Ok(bytes) = base64_decode(encoded.as_bytes()) else { return AuthError::Refused };
    if base64_encode(&bytes, &BASE64_STANDARD) != encoded.as_bytes() {
        return AuthError::Refused;
    }
    let Ok(json) = makepad_strict_json::parse(&bytes) else { return AuthError::Refused };
    let status = json.get("status");
    let unauthorized = status.and_then(|s| s.as_str()) == Some("401") || status.and_then(|s| s.as_u64()) == Some(401);
    let valid_scope = match json.get("scope") {
        None => true,
        Some(value) => value.as_str().is_some_and(|s| s.split_ascii_whitespace().any(|scope| scope == FULL_MAIL_SCOPE)),
    };
    if unauthorized && valid_scope { AuthError::Stale } else { AuthError::Refused }
}

pub(super) fn authenticate<T>(
    tokens: &TokenManager,
    cancel: &CancelToken,
    mut login: impl FnMut(&SecretString) -> Result<T, AuthError>,
) -> Result<T, GmailError> {
    if !tokens.has_scope(FULL_MAIL_SCOPE) {
        return Err(GmailError::AuthRequired("Grant full mail access to use IMAP and SMTP".into()));
    }
    let mut access = tokens.valid_access_token(cancel)?;
    for first in [true, false] {
        if cancel.is_cancelled() {
            return Err(GmailError::Cancelled);
        }
        if !tokens.has_scope(FULL_MAIL_SCOPE) {
            break;
        }
        match login(&payload(tokens.email(), &access)?) {
            Ok(session) => return Ok(session),
            Err(AuthError::Stale) if first => access = tokens.refresh_after_401(access.as_str(), cancel)?,
            Err(AuthError::Stale | AuthError::Refused) => break,
            Err(AuthError::Other(e)) => return Err(e),
        }
    }
    let reason = "Gmail refused XOAUTH2. Verify the account and approve full mail access.";
    tokens.require_reauth(reason);
    Err(GmailError::AuthRequired(reason.into()))
}

pub(super) struct Endpoint {
    host: &'static str,
    port: u16,
    #[cfg(test)]
    fixture: Option<(std::net::SocketAddr, makepad_os_net::tls13::TlsVerifyMode)>,
}

impl Endpoint {
    pub(super) const fn new(host: &'static str, port: u16) -> Self {
        Self { host, port, #[cfg(test)] fixture: None }
    }

    fn dial(&self) -> io::Result<TcpStream> {
        #[cfg(not(test))]
        {
            makepad_network::lan::connect_host("mail", self.host, self.port, Some(Duration::from_secs(15)))
        }
        #[cfg(test)]
        {
            // In a test build even the production entry points cannot resolve
            // names or dial provider ports.
            let Some((addr, _)) = &self.fixture else { return Err(io::ErrorKind::PermissionDenied.into()) };
            assert_eq!(addr.ip(), std::net::Ipv4Addr::LOCALHOST);
            assert!(matches!(self.port, 465 | 587 | 993));
            TcpStream::connect_timeout(addr, Duration::from_millis(500))
        }
    }

    fn tls(&self) -> TlsClientConfig {
        let config = TlsClientConfig::webpki(self.host);
        #[cfg(test)]
        let config = TlsClientConfig {
            verify: self.fixture.as_ref().unwrap().1.clone(),
            ..config
        };
        config
    }
}

// Apply the timeout below TLS, including during the handshake. Retrying
// interrupted socket operations here never reissues a protocol command.
pub(super) struct Socket {
    tcp: TcpStream,
    cancel: CancelToken,
    limit: Duration,
}

impl Socket {
    fn transfer(&self, mut op: impl FnMut(&mut &TcpStream) -> io::Result<usize>) -> io::Result<usize> {
        let start = Instant::now();
        loop {
            if self.cancel.is_cancelled() {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            if start.elapsed() >= self.limit {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match op(&mut &self.tcp) {
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {}
                result => return result,
            }
        }
    }
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer(|tcp| tcp.read(buf))
    }
}
impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.transfer(|tcp| tcp.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

fn network_error(cancel: &CancelToken) -> GmailError {
    if cancel.is_cancelled() {
        GmailError::Cancelled
    } else {
        GmailError::Unavailable("Mail server connection lost or timed out".into())
    }
}

pub(super) struct Wire<S = TlsStream<Socket>> {
    reader: BufReader<S>,
    cancel: CancelToken,
}

impl Wire<Socket> {
    pub(super) fn dial(endpoint: &Endpoint, cancel: &CancelToken) -> Result<Self, GmailError> {
        if cancel.is_cancelled() {
            return Err(GmailError::Cancelled);
        }
        let tcp = endpoint.dial().map_err(|_| network_error(cancel))?;
        let slice = Some(Duration::from_millis(100));
        tcp.set_read_timeout(slice).and_then(|_| tcp.set_write_timeout(slice)).map_err(|_| network_error(cancel))?;
        let _ = tcp.set_nodelay(true);
        let socket = Socket { tcp, cancel: cancel.clone(), limit: Duration::from_secs(60) };
        Ok(Self { reader: BufReader::new(socket), cancel: cancel.clone() })
    }

    pub(super) fn tls(self, endpoint: &Endpoint) -> Result<Wire, GmailError> {
        if !self.reader.buffer().is_empty() {
            return Err(GmailError::Protocol("Unexpected data before TLS".into()));
        }
        #[cfg(not(test))]
        let random = {
            let mut random = [0; 96];
            makepad_network::blocking_http::secure_random(&mut random)
                .map_err(|_| GmailError::Terminal("Secure randomness unavailable".into()))?;
            random
        };
        #[cfg(test)]
        let random = [13; 96];
        let tls = TlsStream::connect(self.reader.into_inner(), endpoint.tls(), &random).map_err(|_| {
            if self.cancel.is_cancelled() {
                GmailError::Cancelled
            } else {
                GmailError::Unavailable("Could not establish verified TLS to the mail server".into())
            }
        })?;
        Ok(Wire { reader: BufReader::new(tls), cancel: self.cancel })
    }
}

impl<S: Read + Write> Wire<S> {
    pub(super) fn write(&mut self, data: &[u8]) -> Result<(), GmailError> {
        if self.cancel.is_cancelled() {
            return Err(GmailError::Cancelled);
        }
        let stream = self.reader.get_mut();
        stream.write_all(data).and_then(|_| stream.flush()).map_err(|_| network_error(&self.cancel))
    }

    pub(super) fn line(&mut self) -> Result<String, GmailError> {
        if self.cancel.is_cancelled() {
            return Err(GmailError::Cancelled);
        }
        let mut line = Vec::new();
        if self.reader.read_until(b'\n', &mut line).map_err(|_| network_error(&self.cancel))? == 0 {
            return Err(network_error(&self.cancel));
        }
        if !line.ends_with(b"\r\n") || line[..line.len() - 2].iter().any(|&b| matches!(b, b'\r' | 0)) {
            return Err(GmailError::Protocol("Malformed mail server reply".into()));
        }
        line.truncate(line.len() - 2);
        String::from_utf8(line).map_err(|_| GmailError::Protocol("Invalid mail server reply encoding".into()))
    }
}

impl Wire {
    pub(super) fn literal(&mut self, len: u32) -> Result<Vec<u8>, GmailError> {
        // Grow with received bytes, never allocate the advertised size up front.
        let mut data = Vec::new();
        let mut remaining = len as usize;
        while remaining != 0 {
            if self.cancel.is_cancelled() {
                return Err(GmailError::Cancelled);
            }
            let bytes = self.reader.fill_buf().map_err(|_| network_error(&self.cancel))?;
            if bytes.is_empty() {
                return Err(network_error(&self.cancel));
            }
            let n = remaining.min(bytes.len());
            data.try_reserve(n).map_err(|_| GmailError::Unavailable("Insufficient memory for this message".into()))?;
            data.extend_from_slice(&bytes[..n]);
            self.reader.consume(n);
            remaining -= n;
        }
        Ok(data)
    }
}

#[cfg(test)]
pub(super) mod mock {
    use super::*;
    use crate::{
        credentials::MemoryCredentialStore,
        gmail::{oauth::{OAuthClientConfig, OAuthEndpoints, OAuthTokens}, Transport},
    };
    use makepad_os_net::{
        crypto::{der_tlv, ecdsa_der_from_raw, p256_key_from_secret, p256_sign_rfc6979},
        roots::RootStore,
        tls13::{TlsServerConfig, TlsVerifyMode},
    };
    use std::{net::TcpListener, sync::{Arc, OnceLock}, thread::JoinHandle};

    pub const EMAIL: &str = "a@example.test";
    pub const RESPONSE: &str = "dXNlcj1hQGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciBmYWtlLWFjY2VzcwEB";
    pub const FORBIDDEN: &str = "eyJzdGF0dXMiOiI0MDMiLCJzY29wZSI6ImRpZmZlcmVudCIsInRyYWNlIjoiZmFrZS1hY2Nlc3MifQ==";
    pub const STALE: &str = "eyJzdGF0dXMiOiI0MDEiLCJzY29wZSI6Imh0dHBzOi8vbWFpbC5nb29nbGUuY29tLyJ9";

    pub fn manager(token: &str, scope: &str, token_url: &str) -> TokenManager {
        let config = OAuthClientConfig {
            client_id: "synthetic-client".into(),
            client_secret: None,
            endpoints: OAuthEndpoints { auth_url: String::new(), token_url: token_url.into(), revoke_url: String::new() },
            transport: Transport::GmailSmtpImap,
        };
        let initial = OAuthTokens {
            access_token: SecretString::new(token.into()),
            refresh_token: SecretString::new("synthetic-refresh".into()),
            scope: scope.into(),
            expires_at_unix: 3600,
            refresh_margin_secs: 300,
        };
        TokenManager::with_clock(EMAIL.into(), config, Arc::new(MemoryCredentialStore::new()), initial, Box::new(|| 10))
    }

    pub fn tokens() -> TokenManager {
        manager("fake-access", FULL_MAIL_SCOPE, "")
    }

    fn seq(fields: &[&[u8]]) -> Vec<u8> {
        der_tlv(0x30, &fields.concat())
    }

    fn name(cn: &[u8]) -> Vec<u8> {
        seq(&[&der_tlv(0x31, &seq(&[&[6, 3, 85, 4, 3], &der_tlv(12, cn)]))])
    }

    // A test-only P-256 CA issues a SAN-bearing server certificate. The
    // client sees only these anchors, an explicit UTC time and a loopback
    // socket. Verification uses the same TLS stack as a normal session.
    fn certificate(ca: bool, key: &[u8; 97], issuer_secret: &[u8; 32]) -> Vec<u8> {
        let algorithm = seq(&[&[6, 8, 42, 134, 72, 206, 61, 4, 3, 2]]);
        let root = name(b"Test mail CA");
        let subject = if ca { root.clone() } else { name(b"Test mail server") };
        let validity = seq(&[&der_tlv(23, b"250101000000Z"), &der_tlv(23, b"350101000000Z")]);
        let public = seq(&[
            &seq(&[&[6, 7, 42, 134, 72, 206, 61, 2, 1], &[6, 8, 42, 134, 72, 206, 61, 3, 1, 7]]),
            &der_tlv(3, &[&[0][..], &key[..65]].concat()),
        ]);
        let extension = if ca {
            seq(&[&[6, 3, 85, 29, 19], &[1, 1, 255], &der_tlv(4, &seq(&[&[1, 1, 255]]))])
        } else {
            let names = seq(&[&der_tlv(130, b"smtp.gmail.com"), &der_tlv(130, b"imap.gmail.com")]);
            seq(&[&[6, 3, 85, 29, 17], &der_tlv(4, &names)])
        };
        let tbs = seq(&[
            &[160, 3, 2, 1, 2], &[2, 1, if ca { 1 } else { 2 }], &algorithm, &root,
            &validity, &subject, &public, &der_tlv(163, &seq(&[&extension])),
        ]);
        let signature = ecdsa_der_from_raw(&p256_sign_rfc6979(issuer_secret, &tbs).unwrap());
        seq(&[&tbs, &algorithm, &der_tlv(3, &[&[0][..], signature.as_slice()].concat())])
    }

    pub fn pki() -> &'static (TlsVerifyMode, TlsServerConfig) {
        static PKI: OnceLock<(TlsVerifyMode, TlsServerConfig)> = OnceLock::new();
        PKI.get_or_init(|| {
            let secret = [7; 32];
            let ca = p256_key_from_secret(&secret).unwrap();
            let key = p256_key_from_secret(&[9; 32]).unwrap();
            let mut roots = RootStore::empty();
            roots.add_cert_der(&certificate(true, &ca, &secret)).unwrap();
            let verify = TlsVerifyMode::WebPki { roots: Arc::new(roots), now_utc_secs: Some(1_800_000_000) };
            (verify, TlsServerConfig { key_x963: key, cert_der: certificate(false, &key, &secret) })
        })
    }

    pub struct Peer<S = TcpStream>(S);

    impl Peer {
        pub fn accept(listener: &TcpListener) -> Self {
            let (socket, addr) = listener.accept().unwrap();
            assert!(addr.ip().is_loopback());
            let timeout = Some(Duration::from_millis(800));
            socket.set_read_timeout(timeout).unwrap();
            socket.set_write_timeout(timeout).unwrap();
            socket.set_nodelay(true).unwrap();
            Self(socket)
        }

        pub fn tls(self) -> Peer<TlsStream<TcpStream>> {
            Peer(TlsStream::accept(self.0, pki().1.clone(), &[11; 96]).unwrap())
        }

        pub fn expect_tls_abort(self) {
            assert!(TlsStream::accept(self.0, pki().1.clone(), &[11; 96]).is_err());
        }
    }

    impl<S: Read + Write> Peer<S> {
        pub fn command(&mut self) -> Option<String> {
            let mut line = Vec::new();
            let mut byte = [0];
            while !line.ends_with(b"\r\n") {
                if self.0.read(&mut byte).ok()? == 0 { return None; }
                line.push(byte[0]);
            }
            line.truncate(line.len() - 2);
            Some(String::from_utf8(line).unwrap())
        }

        pub fn reply(&mut self, data: impl AsRef<[u8]>) {
            self.0.write_all(data.as_ref()).unwrap();
            self.0.flush().unwrap();
        }

        pub fn expect(&mut self, expected: &str) {
            let mut bytes = vec![0; expected.len()];
            self.0.read_exact(&mut bytes).unwrap();
            assert!(bytes == expected.as_bytes(), "unexpected mail protocol bytes");
        }

        pub fn closed(&mut self) {
            let mut buf = [0; 1];
            match self.0.read(&mut buf) {
                Ok(0) => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => {}
                _ => panic!("expected the connection to close without another command"),
            }
        }
    }

    pub fn listener(mut endpoint: Endpoint) -> (Endpoint, TcpListener) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        endpoint.fixture = Some((listener.local_addr().unwrap(), pki().0.clone()));
        (endpoint, listener)
    }

    pub fn server(endpoint: Endpoint, run: impl FnOnce(Peer) + Send + 'static) -> (Endpoint, JoinHandle<()>) {
        let (endpoint, listener) = listener(endpoint);
        let handle = std::thread::spawn(move || run(Peer::accept(&listener)));
        (endpoint, handle)
    }
}

#[cfg(test)]
mod tests {
    use super::{mock::*, *};
    use crate::gmail::testutil::{MockResponse, MockServer};
    use makepad_os_net::{
        roots::RootStore,
        tls13::TlsVerifyMode,
        tls13_verify::verify_server_chain,
    };
    use std::sync::Arc;

    #[test]
    fn exact_sasl_and_no_secrets_in_diagnostics() {
        let token = SecretString::new("~".into());
        let response = payload(EMAIL, &token).unwrap();
        assert_eq!(response.as_str(), "dXNlcj1hQGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciB+AQE=");
        assert_eq!(base64_decode(response.as_str().as_bytes()).unwrap(), b"user=a@example.test\x01auth=Bearer ~\x01\x01");
        assert_eq!(format!("{response:?}"), "[REDACTED]");
        assert!(payload("", &token).is_err());
        assert!(payload("a@example.test\r\n", &token).is_err());
        assert!(payload(EMAIL, &SecretString::new("secret\x01".into())).is_err());
        assert!(matches!(challenge(STALE), AuthError::Stale));
        for text in [FORBIDDEN, "?", "e30="] {
            let error = challenge(text);
            assert!(matches!(error, AuthError::Refused));
            assert!(!format!("{error:?}").contains("fake-access"));
        }
    }

    #[test]
    fn no_login_with_modify_scope_or_cancel_or_real_endpoint() {
        let cancel = CancelToken::new();
        let modified = manager("fake", "https://www.googleapis.com/auth/gmail.modify", "");
        let result: Result<(), _> = authenticate(&modified, &cancel, |_| panic!("unexpected login"));
        assert!(matches!(result, Err(GmailError::AuthRequired(_))));
        assert!(Endpoint::new("imap.gmail.com", 993).dial().is_err());
        cancel.cancel();
        assert_eq!(authenticate(&tokens(), &cancel, |_| Ok(())), Err(GmailError::Cancelled));
    }

    #[test]
    fn stale_token_refreshes_only_once() {
        let mock = MockServer::start(|_| MockResponse::json(200, r#"{"access_token":"new","token_type":"Bearer"}"#));
        let account = manager("fake-access", FULL_MAIL_SCOPE, &mock.url);
        let mut attempts = 0;
        let result: Result<(), _> = authenticate(&account, &CancelToken::new(), |response| {
            assert_eq!(response.as_str() == RESPONSE, attempts == 0);
            attempts += 1;
            Err(challenge(STALE))
        });
        assert!(matches!(result, Err(GmailError::AuthRequired(_))));
        assert_eq!(attempts, 2);
        assert_eq!(mock.requests().len(), 1);
        assert!(account.is_reauth_required());
    }

    #[test]
    fn timeout_before_handshake_and_cancel_before_io() {
        let (endpoint, worker) = server(Endpoint::new("imap.gmail.com", 993), |mut peer| peer.closed());
        let cancel = CancelToken::new();
        let mut wire = Wire::dial(&endpoint, &cancel).unwrap();
        wire.reader.get_mut().limit = Duration::ZERO;
        assert!(matches!(wire.line(), Err(GmailError::Unavailable(_))));
        cancel.cancel();
        assert_eq!(wire.write(b"unexpected"), Err(GmailError::Cancelled));
        drop(wire);
        worker.join().unwrap();
    }

    #[test]
    fn wrong_name_aborts_before_any_protocol_bytes() {
        let (endpoint, worker) = server(Endpoint::new("wrong.example.test", 465), Peer::expect_tls_abort);
        let stream = Wire::dial(&endpoint, &CancelToken::new()).unwrap();
        assert!(matches!(stream.tls(&endpoint), Err(GmailError::Unavailable(_))));
        worker.join().unwrap();
    }

    #[test]
    fn webpki_rejects_bad_name_time_and_untrusted_ca() {
        let (verify, server) = pki();
        let leaf = std::slice::from_ref(&server.cert_der);
        let TlsVerifyMode::WebPki { roots, .. } = verify else { panic!() };
        let mut cfg = TlsClientConfig::webpki("smtp.gmail.com");
        cfg.verify = verify.clone();
        assert!(verify_server_chain(leaf, &cfg).is_ok());
        cfg.server_name = Some("wrong.example.test".into());
        assert!(verify_server_chain(leaf, &cfg).is_err());
        cfg.server_name = Some("imap.gmail.com".into());
        for time in [0, 2_500_000_000] {
            cfg.verify = TlsVerifyMode::WebPki { roots: roots.clone(), now_utc_secs: Some(time) };
            assert!(verify_server_chain(leaf, &cfg).is_err());
        }
        cfg.verify = TlsVerifyMode::WebPki { roots: Arc::new(RootStore::empty()), now_utc_secs: Some(1_800_000_000) };
        assert!(verify_server_chain(leaf, &cfg).is_err());
    }
}
