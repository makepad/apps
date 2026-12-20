//! Google sign-in for a native app (RFC 8252): an external browser, a
//! single-use listener on 127.0.0.1, PKCE with S256 and a checked `state`;
//! then the token calls, and one manager that refreshes the access token
//! for every request of the account.
use super::{
    encoding::{base64url_encode_nopad, constant_time_eq, form_encode, percent_decode_query},
    GmailError, Transport,
};
use crate::credentials::{token_store_key, AccountConfigStore, CredentialError, CredentialStore, SavedAccount, SecretBytes, SecretString};
use makepad_network::blocking_http::{request_no_redirect, secure_random, CancelToken, Error as HttpError, Limits, Request, Response};
use makepad_strict_json::{parse, Value};
use std::{
    collections::HashMap,
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub const GMAIL_SCOPES: &str =
    "https://www.googleapis.com/auth/gmail.modify https://www.googleapis.com/auth/userinfo.email";
pub const REQUIRED_GMAIL_SCOPE: &str = "https://www.googleapis.com/auth/gmail.modify";
pub const FULL_MAIL_SCOPE: &str = "https://mail.google.com/";

impl Transport {
    fn scopes(self) -> &'static str {
        match self {
            Self::GmailRest => GMAIL_SCOPES,
            // XOAUTH2 needs the address of the signed-in user. Ask for
            // the verified address at sign-in without a Gmail API probe.
            Self::GmailSmtpImap => "https://mail.google.com/ openid email",
        }
    }

    pub fn granted(self, scopes: &str) -> bool {
        let required = match self {
            Self::GmailRest => REQUIRED_GMAIL_SCOPE,
            Self::GmailSmtpImap => FULL_MAIL_SCOPE,
        };
        scopes.split_ascii_whitespace().any(|scope| scope == required)
    }
}
pub const MAIL_USER_AGENT: &str = "MakepadMail/0.1";
pub const PROACTIVE_REFRESH_MARGIN_SECS: i64 = 300;
/// How long the sign-in waits for the browser to come back.
pub const CALLBACK_TIMEOUT: Duration = Duration::from_secs(180);

const CALLBACK_SLICE: Duration = Duration::from_millis(10);
const MAX_CALLBACK_HEAD: usize = 16 * 1024;
const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);
const REVOKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OAuthError {
    /// The system gave no random bytes.
    Random,
    /// The loopback listener could not be opened.
    Listen(String),
    Cancelled,
    TimedOut,
    /// The person pressed Cancel on Google's page.
    UserDenied,
    /// Google ended the sign-in with this error code.
    ProviderError(String),
    Network(String),
    InvalidResponse(String),
    /// The Gmail permission was not granted.
    MissingRequiredScope,
    MissingRefreshToken,
    RetryLater(Duration),
    InvalidClient,
    InvalidGrant(String),
    Rejected { status: u16, error: String },
}

impl std::fmt::Display for OAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OAuthError::Random => f.write_str("The system gave no random numbers for a safe sign-in"),
            OAuthError::Listen(text) => write!(f, "Cannot listen for the sign-in on this computer: {text}"),
            OAuthError::Cancelled => f.write_str("Sign-in cancelled"),
            OAuthError::TimedOut => f.write_str("The sign-in was not finished in the browser in time"),
            OAuthError::UserDenied => f.write_str("Access was not granted in the browser"),
            OAuthError::ProviderError(code) => write!(f, "Google ended the sign-in: {code}"),
            OAuthError::InvalidClient => f.write_str("Check the Desktop OAuth client ID and its matching secret."),
            OAuthError::Network(text) => write!(f, "Cannot reach Google: {text}"),
            OAuthError::InvalidResponse(text) => write!(f, "Unexpected answer from Google: {text}"),
            OAuthError::MissingRequiredScope => f.write_str(
                "Mail was not given permission to read and change Gmail. Sign in again and leave the Gmail box ticked.",
            ),
            OAuthError::MissingRefreshToken => {
                f.write_str("Google did not grant offline access. Sign in again and approve the request.")
            }
            OAuthError::RetryLater(delay) => write!(f, "Google asked Mail to wait {} seconds.", delay.as_secs()),
            OAuthError::InvalidGrant(code) => write!(f, "Google no longer accepts this sign-in ({code})"),
            OAuthError::Rejected { status, error } => write!(f, "Google refused the request (HTTP {status} {error})"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct OAuthEndpoints {
    pub auth_url: String,
    pub token_url: String,
    pub revoke_url: String,
}

impl Default for OAuthEndpoints {
    fn default() -> Self {
        Self {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            revoke_url: "https://oauth2.googleapis.com/revoke".into(),
        }
    }
}

#[derive(Clone)]
pub struct OAuthClientConfig {
    pub transport: Transport,
    pub client_id: String,
    pub client_secret: Option<SecretString>,
    pub endpoints: OAuthEndpoints,
}

impl std::fmt::Debug for OAuthClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthClientConfig")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "[REDACTED]"))
            .field("endpoints", &self.endpoints)
            .finish()
    }
}

#[derive(Clone)]
pub struct OAuthTokens {
    pub access_token: SecretString,
    pub refresh_token: SecretString,
    pub expires_at_unix: i64,
    pub refresh_margin_secs: i64,
    pub scope: String,
}

impl std::fmt::Debug for OAuthTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthTokens")
            .field("access_token", &"[REDACTED]")
            .field("refresh_token", &"[REDACTED]")
            .field("expires_at_unix", &self.expires_at_unix)
            .finish()
    }
}

fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

impl OAuthTokens {
    /// The one blob kept in credential storage for an account.
    pub fn to_secret_json(&self) -> SecretString {
        let mut out = String::with_capacity(
            160 + self.access_token.as_str().len() + self.refresh_token.as_str().len() + self.scope.len(),
        );
        out.push_str("{\"refresh_token\":");
        json_string(&mut out, self.refresh_token.as_str());
        out.push_str(",\"access_token\":");
        json_string(&mut out, self.access_token.as_str());
        out.push_str(&format!(",\"expires_at_unix\":{},\"refresh_margin_secs\":{},\"scope\":", self.expires_at_unix, self.refresh_margin_secs));
        json_string(&mut out, &self.scope);
        out.push('}');
        SecretString::new(out)
    }
    pub fn from_json(bytes: &[u8]) -> Result<Self, CredentialError> {
        let invalid = || CredentialError::InvalidData("invalid saved token record".into());
        let value = parse(bytes).map_err(|_| invalid())?;
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        let access_token = SecretString::new(text("access_token"));
        let refresh_token = SecretString::new(text("refresh_token"));
        let scope = text("scope");
        if !valid_token(access_token.as_str()) || !valid_token(refresh_token.as_str())
            || !(Transport::GmailRest.granted(&scope) || Transport::GmailSmtpImap.granted(&scope))
        {
            return Err(invalid());
        }
        let expires_at_unix = value.get("expires_at_unix").and_then(Value::as_i64)
            .filter(|time| *time >= 0).ok_or_else(invalid)?;
        let refresh_margin_secs = match value.get("refresh_margin_secs") {
            None => PROACTIVE_REFRESH_MARGIN_SECS,
            Some(value) => value.as_i64().filter(|n| (0..=PROACTIVE_REFRESH_MARGIN_SECS).contains(n))
                .ok_or_else(invalid)?,
        };
        Ok(Self {
            access_token, refresh_token, expires_at_unix, refresh_margin_secs, scope,
        })
    }
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic())
}

/// The saved tokens of `email`, if any.
pub fn load_tokens(store: &dyn CredentialStore, email: &str) -> Result<Option<OAuthTokens>, CredentialError> {
    match store.get(&token_store_key(email))? {
        Some(secret) => OAuthTokens::from_json(secret.as_bytes()).map(Some),
        None => Ok(None),
    }
}

pub fn save_tokens(store: &dyn CredentialStore, email: &str, tokens: &OAuthTokens) -> Result<(), CredentialError> {
    store.set(&token_store_key(email), tokens.to_secret_json().as_str().as_bytes())
}

pub struct PkceChallenge {
    pub verifier: SecretString,
    pub challenge: String,
    pub state: SecretString,
}

impl PkceChallenge {
    pub fn generate() -> Result<Self, OAuthError> {
        Self::generate_with(secure_random)
    }

    fn generate_with(mut draw: impl FnMut(&mut [u8]) -> std::io::Result<()>) -> Result<Self, OAuthError> {
        let (mut verifier, mut state) = ([0u8; 32], [0u8; 32]);
        draw(&mut verifier).map_err(|_| OAuthError::Random)?;
        draw(&mut state).map_err(|_| OAuthError::Random)?;
        Ok(Self::from_entropy(verifier, state))
    }
    pub fn from_entropy(verifier_bytes: [u8; 32], state_bytes: [u8; 32]) -> Self {
        let verifier = base64url_encode_nopad(&verifier_bytes);
        let challenge = base64url_encode_nopad(&makepad_network::digest::sha256_hash(verifier.as_bytes()));
        Self {
            verifier: SecretString::new(verifier),
            challenge,
            state: SecretString::new(base64url_encode_nopad(&state_bytes)),
        }
    }
}

const SUCCESS_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Makepad Mail</title><h2>Return to Mail to finish</h2><p>You can close this tab.</p>";
const DENIED_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Makepad Mail</title><h2>Sign-in was not completed</h2><p>You can close this tab and try again from Mail.</p>";
const REFUSED_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Makepad Mail</title><p>This request was not accepted.</p>";

/// Only the internally generated, single-use redirect can set Location.
/// Never echo a target, Host or query string from the request.
fn respond(stream: &mut TcpStream, status: &str, page: &str, location: Option<&str>) -> bool {
    let extra = location.map(|url| format!("Location: {url}\r\n")).unwrap_or_default();
    let response = format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let sent = stream.write_all(response.as_bytes()).is_ok();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    sent
}

fn query_pairs(query: &str) -> Option<HashMap<String, String>> {
    let mut pairs = HashMap::new();
    for piece in query.split('&') {
        let (key, value) = piece.split_once('=')?;
        let key = percent_decode_query(key).ok()?;
        let value = percent_decode_query(value).ok()?;
        if key.is_empty() || value.chars().any(char::is_control) || pairs.insert(key, value).is_some() {
            return None;
        }
    }
    Some(pairs)
}

struct CallbackConnection {
    stream: TcpStream,
    head: Vec<u8>,
    deadline: Instant,
}

impl CallbackConnection {
    // A speculative connection must never block the actual callback.
    fn pending(&mut self, flow: &PendingAuthFlow, answer: &mut Option<Result<String, OAuthError>>) -> bool {
        let mut chunk = [0; 2048];
        while self.head.len() < MAX_CALLBACK_HEAD {
            let from = self.head.len().saturating_sub(3);
            match self.stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => self.head.extend_from_slice(&chunk[..n]),
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    if Instant::now() < self.deadline {
                        return true;
                    }
                    break;
                }
                Err(_) => break,
            }
            if self.head[from..].windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                if self.head.len() <= MAX_CALLBACK_HEAD {
                    if let Ok(head) = std::str::from_utf8(&self.head) {
                        *answer = flow.handle_callback(&mut self.stream, head);
                        return false;
                    }
                }
                break;
            }
        }
        respond(&mut self.stream, "400 Bad Request", REFUSED_PAGE, None);
        false
    }
}

/// A sign-in that has its listener open and its browser URL ready.
pub struct PendingAuthFlow {
    pub authorize_url: String,
    /// WM and desktop launchers receive only this one-use local handoff.
    pub launch_url: String,
    pub launched: Arc<AtomicBool>,
    authority: String,
    pub redirect_uri: String,
    pub pkce: PkceChallenge,
    listener: TcpListener,
}

impl PendingAuthFlow {
    pub fn start(config: &OAuthClientConfig, login_hint: Option<&str>) -> Result<Self, OAuthError> {
        Self::start_with(config, login_hint, PkceChallenge::generate()?)
    }
    fn start_with(config: &OAuthClientConfig, login_hint: Option<&str>, pkce: PkceChallenge) -> Result<Self, OAuthError> {
        // 127.0.0.1 only, on a port the system picks: never a wildcard address.
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| OAuthError::Listen(e.to_string()))?;
        listener.set_nonblocking(true).map_err(|e| OAuthError::Listen(e.to_string()))?;
        let port = listener.local_addr().map_err(|e| OAuthError::Listen(e.to_string()))?.port();
        let authority = format!("127.0.0.1:{port}");
        let redirect_uri = format!("http://{authority}/callback");
        let mut nonce = [0; 32];
        secure_random(&mut nonce).map_err(|_| OAuthError::Random)?;
        let launch_url = format!("http://{authority}/mail-sign-in/{}", base64url_encode_nopad(&nonce));
        let mut pairs = vec![
            ("client_id", config.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", config.transport.scopes()),
            ("code_challenge", pkce.challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", pkce.state.as_str()),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ];
        if let Some(hint) = login_hint.filter(|hint| !hint.is_empty()) {
            pairs.push(("login_hint", hint));
        }
        let authorize_url = format!("{}?{}", config.endpoints.auth_url, form_encode(&pairs));
        if authorize_url.chars().any(char::is_control) {
            return Err(OAuthError::InvalidClient);
        }
        Ok(Self {
            authorize_url, redirect_uri, launch_url, launched: Arc::new(AtomicBool::new(false)),
            authority, pkce, listener,
        })
    }

    fn handle_callback(&self, stream: &mut TcpStream, head: &str) -> Option<Result<String, OAuthError>> {
        let reject = |stream: &mut TcpStream, status: &str| {
            respond(stream, status, REFUSED_PAGE, None);
            None
        };
        let bad = "400 Bad Request";
        let Some(head) = head.strip_suffix("\r\n\r\n") else { return reject(stream, bad) };
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (Some(method), Some(target), Some("HTTP/1.0" | "HTTP/1.1"), None) =
            (first.next(), first.next(), first.next(), first.next())
        else {
            return reject(stream, bad);
        };
        if method != "GET" {
            return reject(stream, "405 Method Not Allowed");
        }
        let mut host = None;
        for line in lines {
            let Some((key, value)) = line.split_once(':') else { return reject(stream, bad) };
            if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic())
                || value.bytes().any(|b| b.is_ascii_control() && b != b'\t')
                || key.eq_ignore_ascii_case("transfer-encoding")
                || (key.eq_ignore_ascii_case("content-length") && value.trim() != "0")
            {
                return reject(stream, bad);
            }
            if key.eq_ignore_ascii_case("host") && host.replace(value.trim_matches([' ', '\t'])).is_some() {
                return reject(stream, bad);
            }
        }
        if host != Some(self.authority.as_str()) || target.contains('#') || !target.bytes().all(|b| b.is_ascii_graphic()) {
            return reject(stream, bad);
        }

        let handoff = &self.launch_url["http://".len() + self.authority.len()..];
        if constant_time_eq(target.as_bytes(), handoff.as_bytes()) && !self.launched.load(Ordering::Acquire) {
            if respond(stream, "302 Found", "", Some(&self.authorize_url)) {
                self.launched.store(true, Ordering::Release);
            }
            return None;
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path != "/callback" {
            return reject(stream, "404 Not Found");
        }
        let Some(mut pairs) = query_pairs(query) else { return reject(stream, bad) };
        let state = pairs.remove("state").unwrap_or_default();
        if !constant_time_eq(state.as_bytes(), self.pkce.state.as_str().as_bytes()) {
            return reject(stream, bad);
        }
        match (pairs.remove("code"), pairs.remove("error")) {
            (Some(code), None) if !code.trim().is_empty() => {
                respond(stream, "200 OK", SUCCESS_PAGE, None);
                Some(Ok(code))
            }
            (None, Some(error)) if !error.trim().is_empty() => {
                respond(stream, "200 OK", DENIED_PAGE, None);
                Some(Err(match error.as_str() {
                    "access_denied" => OAuthError::UserDenied,
                    "invalid_client" | "unauthorized_client" => OAuthError::InvalidClient,
                    _ => OAuthError::ProviderError("authorization failed".into()),
                }))
            }
            _ => reject(stream, bad),
        }
    }

    /// Wait for the browser's redirect and return the authorization code.
    /// The listener answers one sign-in and closes when this returns.
    pub fn wait_for_callback(self, cancel: &CancelToken, timeout: Duration) -> Result<String, OAuthError> {
        let deadline = Instant::now() + timeout;
        let mut connections = Vec::new();
        loop {
            if cancel.is_cancelled() {
                return Err(OAuthError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(OAuthError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, peer)) => {
                    if peer.ip().is_loopback() && stream.set_nonblocking(true).is_ok() {
                        connections.push(CallbackConnection {
                            stream, head: Vec::new(), deadline: Instant::now() + Duration::from_secs(1),
                        });
                    }
                }
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::ConnectionAborted) => {}
                Err(error) => return Err(OAuthError::Listen(error.to_string())),
            }
            let mut answer = None;
            connections.retain_mut(|connection| {
                answer.is_none() && !cancel.is_cancelled() && Instant::now() < deadline
                    && connection.pending(&self, &mut answer)
            });
            if cancel.is_cancelled() {
                return Err(OAuthError::Cancelled);
            }
            if let Some(result) = answer {
                return result;
            }
            std::thread::sleep(CALLBACK_SLICE.min(deadline.saturating_duration_since(Instant::now())));
        }
    }
}

fn post_form(url: &str, pairs: &[(&str, &str)], cancel: &CancelToken, timeout: Duration) -> Result<Response, OAuthError> {
    #[cfg(test)]
    if !super::testutil::is_loopback(url) {
        return Err(OAuthError::Network("Tests require an ephemeral loopback endpoint".into()));
    }
    let limits = Limits { connect_timeout: timeout, idle_timeout: timeout, ..Limits::default() };
    let request = Request::post(url)
        .user_agent(MAIL_USER_AGENT)
        .and_then(|request| request.header("Content-Type", "application/x-www-form-urlencoded"))
        .and_then(|request| request.header("Accept", "application/json"))
        .map_err(|error| OAuthError::Network(error.to_string()))?
        .body(form_encode(pairs).into_bytes())
        .limits(limits)
        .cancel_token(cancel.clone());
    match request_no_redirect(request) {
        Ok(response) => Ok(response),
        Err(HttpError::Cancelled) => Err(OAuthError::Cancelled),
        Err(error) => Err(OAuthError::Network(error.to_string())),
    }
}

/// What the token endpoint granted.
struct Grant {
    access_token: SecretString,
    refresh_token: Option<SecretString>,
    expires_at_unix: i64,
    refresh_margin_secs: i64,
    scope: Option<String>,
}

fn read_grant(mut response: Response, now_unix: i64) -> Result<Grant, OAuthError> {
    let body = SecretBytes::new(std::mem::take(&mut response.body));
    if matches!(response.status, 429 | 503) {
        if let Some(wait) = response.header("retry-after")
            .and_then(|header| super::rate_limit::parse_retry_after(header, now_unix))
        {
            return Err(OAuthError::RetryLater(wait));
        }
    }
    let value = parse(body.as_bytes());
    if response.status != 200 {
        let error = value
            .as_ref()
            .ok()
            .and_then(|value| value.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("");
        return Err(match error {
            "invalid_grant" => OAuthError::InvalidGrant("invalid_grant".into()),
            "invalid_client" | "unauthorized_client" => OAuthError::InvalidClient,
            _ => OAuthError::Rejected { status: response.status, error: "token request failed".into() },
        });
    }
    let value = value.map_err(|_| OAuthError::InvalidResponse("invalid token response".into()))?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
    if !text("token_type").is_some_and(|kind| kind.eq_ignore_ascii_case("Bearer")) {
        return Err(OAuthError::InvalidResponse("the token is not a bearer token".into()));
    }
    let access_token = text("access_token").filter(|token| valid_token(token))
        .ok_or_else(|| OAuthError::InvalidResponse("no valid access token".into()))?;
    if value.get("refresh_token").is_some() && !text("refresh_token").is_some_and(valid_token) {
        return Err(OAuthError::InvalidResponse("invalid refresh token".into()));
    }
    if value.get("scope").is_some() && text("scope").is_none() {
        return Err(OAuthError::MissingRequiredScope);
    }
    let lifetime = match value.get("expires_in") {
        None => 3600,
        Some(value) => value.as_i64().filter(|secs| *secs > 0)
            .ok_or_else(|| OAuthError::InvalidResponse("invalid access token lifetime".into()))?,
    };
    Ok(Grant {
        access_token: SecretString::new(access_token.to_owned()),
        refresh_token: text("refresh_token").map(|token| SecretString::new(token.to_owned())),
        expires_at_unix: now_unix.checked_add(lifetime)
            .ok_or_else(|| OAuthError::InvalidResponse("invalid access token lifetime".into()))?,
        refresh_margin_secs: PROACTIVE_REFRESH_MARGIN_SECS.min(lifetime / 2),
        scope: text("scope").map(str::to_owned),
    })
}

/// Trade the authorization code for tokens (RFC 6749 §4.1.3 with PKCE).
pub fn exchange_authorization_code(
    config: &OAuthClientConfig,
    code: &str,
    redirect_uri: &str,
    verifier: &SecretString,
    now_unix: i64,
    cancel: &CancelToken,
) -> Result<OAuthTokens, OAuthError> {
    let mut pairs = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", config.client_id.as_str()),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier.as_str()),
    ];
    // Google's desktop clients need their secret here even with PKCE.
    if let Some(secret) = config.client_secret.as_ref().filter(|secret| !secret.is_empty()) {
        pairs.push(("client_secret", secret.as_str()));
    }
    let response = post_form(&config.endpoints.token_url, &pairs, cancel, TOKEN_TIMEOUT)?;
    let grant = read_grant(response, now_unix)?;
    let scope = grant.scope.unwrap_or_default();
    // Google lets a person untick single permissions on the consent page.
    if !config.transport.granted(&scope) {
        return Err(OAuthError::MissingRequiredScope);
    }
    Ok(OAuthTokens {
        access_token: grant.access_token,
        refresh_token: grant.refresh_token.ok_or(OAuthError::MissingRefreshToken)?,
        expires_at_unix: grant.expires_at_unix,
        refresh_margin_secs: grant.refresh_margin_secs,
        scope,
    })
}

/// A fresh access token. The result's refresh token is the new one when
/// Google rotated it and `refresh_token` otherwise; its scope is empty when
/// Google did not repeat it.
pub fn refresh_access_token(
    config: &OAuthClientConfig,
    refresh_token: &SecretString,
    now_unix: i64,
    cancel: &CancelToken,
) -> Result<OAuthTokens, OAuthError> {
    let mut pairs = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token.as_str()),
        ("client_id", config.client_id.as_str()),
    ];
    if let Some(secret) = config.client_secret.as_ref().filter(|secret| !secret.is_empty()) {
        pairs.push(("client_secret", secret.as_str()));
    }
    let response = post_form(&config.endpoints.token_url, &pairs, cancel, TOKEN_TIMEOUT)?;
    let grant = read_grant(response, now_unix)?;
    if grant.scope.as_deref().is_some_and(|scope| !config.transport.granted(scope)) {
        return Err(OAuthError::MissingRequiredScope);
    }
    Ok(OAuthTokens {
        access_token: grant.access_token,
        refresh_token: grant.refresh_token.unwrap_or_else(|| refresh_token.clone()),
        expires_at_unix: grant.expires_at_unix,
        refresh_margin_secs: grant.refresh_margin_secs,
        scope: grant.scope.unwrap_or_default(),
    })
}

/// Tell Google to forget a token (and the grant behind a refresh token).
pub fn revoke_token(endpoints: &OAuthEndpoints, token: &SecretString, cancel: &CancelToken) -> Result<(), OAuthError> {
    let response = post_form(&endpoints.revoke_url, &[("token", token.as_str())], cancel, REVOKE_TIMEOUT)?;
    if response.status == 200 {
        Ok(())
    } else {
        Err(OAuthError::Rejected { status: response.status, error: String::new() })
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

struct TokenState {
    tokens: OAuthTokens,
    /// Keep a rotated pair in memory until its durable write succeeds.
    pending_previous: Option<SecretString>,
    last_seen: i64,
    refreshing: bool,
    reauth_required: Option<String>,
    transient_failure: Option<(i64, String)>,
}

/// The tokens of one account, shared by every request. At most one refresh
/// is in flight; once Google refuses the grant nothing is sent until the
/// person signs in again.
pub struct TokenManager {
    email: String,
    config: OAuthClientConfig,
    store: Arc<dyn CredentialStore>,
    saved: Option<(AccountConfigStore, SavedAccount)>,
    state: Mutex<TokenState>,
    changed: Condvar,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
}

/// Ends a refresh however it ends, a panic included, and wakes the waiters.
struct RefreshGuard<'a>(&'a TokenManager);
impl Drop for RefreshGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().refreshing = false;
        self.0.changed.notify_all();
    }
}

impl TokenManager {
    pub fn new(email: String, config: OAuthClientConfig, store: Arc<dyn CredentialStore>, initial: OAuthTokens) -> Self {
        Self::with_clock(email, config, store, initial, Box::new(unix_now))
    }
    pub fn for_account(
        accounts: &AccountConfigStore,
        account: &SavedAccount,
        config: OAuthClientConfig,
        store: Arc<dyn CredentialStore>,
        initial: OAuthTokens,
    ) -> Self {
        let mut manager = Self::new(account.email.clone(), config, store, initial);
        manager.saved = Some((accounts.clone(), account.clone()));
        manager
    }
    pub fn with_clock(
        email: String,
        config: OAuthClientConfig,
        store: Arc<dyn CredentialStore>,
        initial: OAuthTokens,
        clock: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        let reauth_required = (!config.transport.granted(&initial.scope))
            .then(|| OAuthError::MissingRequiredScope.to_string());
        Self {
            email,
            config,
            store,
            saved: None,
            state: Mutex::new(TokenState {
                tokens: initial, pending_previous: None, last_seen: clock(),
                refreshing: false, reauth_required, transient_failure: None,
            }),
            changed: Condvar::new(),
            clock,
        }
    }
    fn lock(&self) -> MutexGuard<'_, TokenState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    pub fn email(&self) -> &str {
        &self.email
    }
    pub fn endpoints(&self) -> &OAuthEndpoints {
        &self.config.endpoints
    }
    pub fn is_reauth_required(&self) -> bool {
        self.lock().reauth_required.is_some()
    }
    pub fn reauth_reason(&self) -> Option<String> {
        self.lock().reauth_required.clone()
    }
    pub fn current_refresh_token(&self) -> Option<SecretString> {
        Some(self.lock().tokens.refresh_token.clone()).filter(|token| !token.is_empty())
    }
    pub fn current_tokens(&self) -> OAuthTokens {
        self.lock().tokens.clone()
    }
    pub fn has_scope(&self, scope: &str) -> bool {
        self.lock().tokens.scope.split_ascii_whitespace().any(|granted| granted == scope)
    }
    /// Stop every request of this account until a new sign-in.
    pub fn require_reauth(&self, reason: &str) {
        {
            let mut state = self.lock();
            state.reauth_required.get_or_insert_with(|| reason.to_owned());
            state.tokens.access_token = SecretString::new(String::new());
        }
        self.changed.notify_all();
    }

    /// Refresh within five minutes of expiry, or halfway through a shorter
    /// grant. Callers arriving during a refresh share its result.
    pub fn valid_access_token(&self, cancel: &CancelToken) -> Result<SecretString, GmailError> {
        if cancel.is_cancelled() {
            return Err(GmailError::Cancelled);
        }
        self.store.check_access().map_err(|error| GmailError::Terminal(error.to_string()))?;
        let (refresh_token, scope) = {
            let mut state = self.lock();
            loop {
                if let Some(reason) = &state.reauth_required {
                    return Err(GmailError::AuthRequired(reason.clone()));
                }
                if cancel.is_cancelled() {
                    return Err(GmailError::Cancelled);
                }
                if !state.refreshing {
                    if let Some(previous) = state.pending_previous.clone() {
                        let tokens = state.tokens.clone();
                        state.refreshing = true;
                        drop(state);
                        let guard = RefreshGuard(self);
                        self.persist(previous, tokens, cancel)?;
                        drop(guard);
                        state = self.lock();
                        continue;
                    }
                    let now = (self.clock)();
                    if now < state.last_seen {
                        state.tokens.expires_at_unix = 0;
                    }
                    state.last_seen = now;
                    let fresh = now.saturating_add(state.tokens.refresh_margin_secs) < state.tokens.expires_at_unix;
                    if fresh && !state.tokens.access_token.is_empty() {
                        let access = state.tokens.access_token.clone();
                        drop(state);
                        if let Some((_, account)) = &self.saved {
                            self.store.check_cached(account, &access)
                                .map_err(|error| GmailError::Terminal(error.to_string()))?;
                        }
                        return if cancel.is_cancelled() { Err(GmailError::Cancelled) } else { Ok(access) };
                    }
                    if let Some((until, reason)) = &state.transient_failure {
                        if now < *until {
                            return Err(GmailError::Unavailable(reason.clone()));
                        }
                    }
                    state.transient_failure = None;
                    state.refreshing = true;
                    break (state.tokens.refresh_token.clone(), state.tokens.scope.clone());
                }
                state = self
                    .changed
                    .wait_timeout(state, Duration::from_millis(100))
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .0;
            }
        };
        // The network call runs without the lock; the guard clears
        // `refreshing` and wakes the waiters on every way out.
        let _refresh = RefreshGuard(self);
        match refresh_access_token(&self.config, &refresh_token, (self.clock)(), cancel) {
            Ok(mut tokens) => {
                if tokens.scope.is_empty() {
                    tokens.scope = scope;
                }
                self.persist(refresh_token, tokens, cancel)
            }
            Err(OAuthError::Cancelled) => Err(GmailError::Cancelled),
            Err(error @ (OAuthError::InvalidGrant(_) | OAuthError::InvalidClient | OAuthError::MissingRequiredScope)) => {
                Err(self.latch(&error))
            }
            // Any other refusal of the request itself will be refused again.
            Err(error @ OAuthError::Rejected { status, .. }) if (400..500).contains(&status) && status != 408 && status != 429 => {
                Err(self.latch(&error))
            }
            Err(error) => {
                let reason = error.to_string();
                let seconds = match error {
                    OAuthError::RetryLater(wait) => wait.as_secs() as i64,
                    _ => 1,
                };
                self.lock().transient_failure = Some(((self.clock)().saturating_add(seconds), reason.clone()));
                Err(GmailError::Unavailable(reason))
            }
        }
    }

    fn persist(&self, previous: SecretString, tokens: OAuthTokens, cancel: &CancelToken) -> Result<SecretString, GmailError> {
        let result = if cancel.is_cancelled() {
            Err("Cancelled".to_owned())
        } else if let Some((accounts, account)) = &self.saved {
            accounts.rotate(&*self.store, account, &previous, &tokens, cancel)
        } else {
            save_tokens(&*self.store, &self.email, &tokens).map_err(|error| error.to_string())
        };
        let mut state = self.lock();
        if let Some(reason) = &state.reauth_required {
            return Err(GmailError::AuthRequired(reason.clone()));
        }
        state.tokens = tokens;
        state.pending_previous = result.is_err().then_some(previous);
        if cancel.is_cancelled() {
            return Err(GmailError::Cancelled);
        }
        result.map_err(|error| GmailError::Terminal(format!(
            "Cannot save refreshed credentials. Retry before closing Mail. {error}"
        )))?;
        Ok(state.tokens.access_token.clone())
    }

    fn latch(&self, error: &OAuthError) -> GmailError {
        let reason = error.to_string();
        let mut state = self.lock();
        state.reauth_required = Some(reason.clone());
        state.tokens.access_token = SecretString::new(String::new());
        GmailError::AuthRequired(reason)
    }

    /// After a 401 for `failed_token`: the token another caller already
    /// refreshed to, or one refresh now.
    pub fn refresh_after_401(&self, failed_token: &str, cancel: &CancelToken) -> Result<SecretString, GmailError> {
        {
            let mut state = self.lock();
            if constant_time_eq(state.tokens.access_token.as_str().as_bytes(), failed_token.as_bytes()) {
                state.tokens.expires_at_unix = 0;
            }
        }
        self.valid_access_token(cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::MemoryCredentialStore;
    use crate::gmail::testutil::{MockResponse, MockServer};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn config(server: Option<&MockServer>, secret: Option<&str>) -> OAuthClientConfig {
        let endpoints = match server {
            Some(server) => OAuthEndpoints {
                auth_url: format!("{}/auth", server.url),
                token_url: format!("{}/token", server.url),
                revoke_url: format!("{}/revoke", server.url),
            },
            None => OAuthEndpoints::default(),
        };
        OAuthClientConfig {
            transport: Transport::GmailRest,
            client_id: "client-1.apps.googleusercontent.com".into(),
            client_secret: secret.map(|secret| SecretString::new(secret.into())),
            endpoints,
        }
    }

    fn tokens(access: &str, refresh: &str, expires_at_unix: i64) -> OAuthTokens {
        OAuthTokens {
            access_token: SecretString::new(access.into()),
            refresh_token: SecretString::new(refresh.into()),
            expires_at_unix,
            refresh_margin_secs: PROACTIVE_REFRESH_MARGIN_SECS,
            scope: GMAIL_SCOPES.into(),
        }
    }

    /// Send one raw request to the flow's listener; the status line and the whole answer.
    fn browser(redirect_uri: &str, request: &str) -> (String, String) {
        let address = redirect_uri.trim_start_matches("http://").trim_end_matches("/callback");
        let address: std::net::SocketAddrV4 = address.parse().unwrap();
        assert!(address.ip().is_loopback() && address.port() != 0);
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        (answer.lines().next().unwrap_or("").to_owned(), answer)
    }

    fn waiting(flow: PendingAuthFlow, cancel: &CancelToken, timeout: Duration) -> std::thread::JoinHandle<Result<String, OAuthError>> {
        let cancel = cancel.clone();
        std::thread::spawn(move || flow.wait_for_callback(&cancel, timeout))
    }

    #[test]
    fn pkce_matches_rfc7636_appendix_b() {
        let mut draws = 0;
        let result = PkceChallenge::generate_with(|output| {
            draws += 1;
            if draws == 2 {
                return Err(std::io::ErrorKind::Unsupported.into());
            }
            output.fill(1);
            Ok(())
        });
        assert!(matches!(result, Err(OAuthError::Random)), "both secure draws must succeed");
        let verifier_bytes = [
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212, 37, 77, 105, 214,
            191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
        ];
        let pkce = PkceChallenge::from_entropy(verifier_bytes, [7; 32]);
        assert_eq!(pkce.verifier.as_str(), "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(pkce.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(pkce.state.as_str().len(), 43, "32 bytes of state, unpadded");
        let (first, second) = (PkceChallenge::generate().unwrap(), PkceChallenge::generate().unwrap());
        assert_ne!(first.verifier, second.verifier, "each sign-in has its own verifier");
        assert_ne!(first.state, second.state, "and its own state");
    }

    #[test]
    fn authorize_url_has_required_google_desktop_params() {
        let flow = PendingAuthFlow::start(&config(None, Some("shh-secret")), Some("user@gmail.com")).unwrap();
        let url = &flow.authorize_url;
        let port = flow.redirect_uri.trim_start_matches("http://127.0.0.1:").trim_end_matches("/callback");
        assert!(port.parse::<u16>().is_ok_and(|port| port != 0), "{}", flow.redirect_uri);
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?client_id=client-1.apps.googleusercontent.com&"));
        for part in [
            "response_type=code".to_owned(),
            "code_challenge_method=S256".to_owned(),
            "access_type=offline".to_owned(),
            "prompt=consent".to_owned(),
            format!("redirect_uri=http%3A%2F%2F127.0.0.1%3A{port}%2Fcallback"),
            "scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.modify%20https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fuserinfo.email".to_owned(),
            format!("code_challenge={}", flow.pkce.challenge),
            format!("state={}", flow.pkce.state.as_str()),
            "login_hint=user%40gmail.com".to_owned(),
        ] {
            assert_eq!(url.split(['?', '&']).filter(|pair| *pair == part).count(), 1);
        }
        assert!(!url.contains("client_secret") && !url.contains("shh-secret"), "the secret never enters the URL");
        assert!(!url.contains(flow.pkce.verifier.as_str()), "nor does the verifier");
        let shown = format!("{:?}", config(None, Some("shh-secret")));
        assert!(!shown.contains("shh-secret"), "{shown}");
    }

    #[test]
    fn loopback_server_ignores_favicon_decodes_code_and_checks_state() {
        let cancel = CancelToken::new();
        let flow = PendingAuthFlow::start(&config(None, None), None).unwrap();
        let (uri, state) = (flow.redirect_uri.clone(), flow.pkce.state.as_str().to_owned());
        let host = flow.authority.clone();
        let wait = waiting(flow, &cancel, Duration::from_secs(2));
        for (target, status) in [("GET /favicon.ico", "404"), ("POST /callback", "405"), ("GET /other", "404")] {
            assert!(browser(&uri, &format!("{target} HTTP/1.1\r\nHost: {host}\r\n\r\n")).0.contains(status));
        }
        let target = format!("/callback?state={state}&code=4abc");
        for header in [
            "Host: x".to_owned(), "Host: 127.0.0.1:0".to_owned(), "X-Test: missing-host".to_owned(),
            format!("Host: {host}\r\nhost: {host}"), format!("Host: {host}\r\nTransfer-Encoding: chunked"),
        ] {
            assert!(browser(&uri, &format!("GET {target} HTTP/1.1\r\n{header}\r\n\r\n")).0.contains("400"));
        }
        for query in [
            "code=a&code=b", "code=a&%63ode=b", "code=%ZZ", "code=", "state=x&code=4abc",
            "code=a&error=access_denied", "code=a&error=", "error=", "code=%0D%0A",
        ] {
            let (status, answer) = browser(&uri, &format!("GET /callback?state={state}&{query} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
            assert!(status.contains("400"));
            assert!(!answer.contains("4abc") && !answer.contains(&state));
        }
        for request in [
            format!("GET {target} HTTP/1.10"), "GET /callback?state=wrong&code=4abc HTTP/1.1".into(),
            "GET /callback?code=4abc HTTP/1.1".into(),
        ] {
            assert!(browser(&uri, &format!("{request}\r\nHost: {host}\r\n\r\n")).0.contains("400"));
        }
        let (status, answer) = browser(
            &uri,
            &format!("GET /callback?state={state}&code=4%2F0Abc%2B123%3D%26&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.modify HTTP/1.1\r\nHost: {host}\r\n\r\n"),
        );
        assert!(status.contains("200"), "{status}");
        for header in ["Cache-Control: no-store", "Referrer-Policy: no-referrer", "X-Content-Type-Options: nosniff"] {
            assert!(answer.contains(header), "{header} missing");
        }
        assert!(answer.contains("Return to Mail to finish") && !answer.contains("connected"));
        assert!(!answer.contains("0Abc"), "the page never repeats the code");
        assert_eq!(wait.join().unwrap(), Ok("4/0Abc+123=&".to_owned()), "the code arrives decoded");
        assert!(TcpStream::connect(&host).is_err(), "single use: the listener is closed");
    }

    #[test]
    fn one_use_local_handoff_preserves_the_encoded_url() {
        let cancel = CancelToken::new();
        let mut client = config(None, Some("secret"));
        client.transport = Transport::GmailSmtpImap;
        let flow = PendingAuthFlow::start(&client, Some("a+b@example.test")).unwrap();
        assert_eq!(flow.authorize_url.matches("scope=https%3A%2F%2Fmail.google.com%2F").count(), 1);
        assert!(flow.authorize_url.contains("scope=https%3A%2F%2Fmail.google.com%2F%20openid%20email"));
        assert!(flow.authorize_url.contains("login_hint=a%2Bb%40example.test"));
        assert!(!flow.launch_url.contains('?') && !flow.launch_url.contains(flow.pkce.state.as_str()));
        let target = flow.launch_url.strip_prefix(&format!("http://{}", flow.authority)).unwrap().to_string();
        let (url, uri, host) = (flow.authorize_url.clone(), flow.redirect_uri.clone(), flow.authority.clone());
        let launched = flow.launched.clone();
        let wait = waiting(flow, &cancel, Duration::from_secs(2));
        for (method, to) in [("POST", host.as_str()), ("GET", "other.test")] {
            assert!(!browser(&uri, &format!("{method} {target} HTTP/1.1\r\nHost: {to}\r\n\r\n")).1.contains("Location:"));
            assert!(!launched.load(Ordering::Acquire));
        }
        let request = format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let (status, answer) = browser(&uri, &request);
        assert!(status.contains("302") && answer.contains(&format!("Location: {url}\r\n")));
        assert!(answer.contains("Cache-Control: no-store") && answer.contains("Referrer-Policy: no-referrer"));
        assert!(!browser(&uri, &request).1.contains("Location:"));
        assert!(launched.load(Ordering::Acquire));
        cancel.cancel();
        assert_eq!(wait.join().unwrap(), Err(OAuthError::Cancelled));
    }

    #[test]
    fn partial_connection_does_not_block_denial_cancel_or_timeout() {
        for outcome in [OAuthError::UserDenied, OAuthError::Cancelled, OAuthError::TimedOut] {
            let cancel = CancelToken::new();
            let flow = PendingAuthFlow::start(&config(None, None), None).unwrap();
            let (uri, host, state) = (flow.redirect_uri.clone(), flow.authority.clone(), flow.pkce.state.as_str().to_owned());
            let mut stalled = TcpStream::connect(&host).unwrap();
            stalled.write_all(b"GET /callback?code=").unwrap();
            let timeout = if outcome == OAuthError::TimedOut { Duration::from_millis(50) } else { Duration::from_secs(2) };
            let wait = waiting(flow, &cancel, timeout);
            if outcome == OAuthError::UserDenied {
                let (status, _) = browser(&uri, &format!("GET /callback?error=access_denied&state={state} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
                assert!(status.contains("200"));
            } else if outcome == OAuthError::Cancelled {
                std::thread::sleep(Duration::from_millis(20));
                cancel.cancel();
            }
            assert_eq!(wait.join().unwrap(), Err(outcome));
            assert!(TcpStream::connect(&host).is_err());
        }
    }

    #[test]
    fn token_exchange_includes_optional_secret_and_rejects_missing_scope() {
        let server = MockServer::start(|request| {
            let scope = "https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/gmail.modify";
            match request.field("code").as_deref() {
                Some("ok") => MockResponse::json(200, &format!(r#"{{"access_token":"at-1","expires_in":3599,"refresh_token":"rt-1","scope":"{scope}","token_type":"bearer"}}"#)),
                Some("noscope") => MockResponse::json(200, r#"{"access_token":"at-1","expires_in":3599,"refresh_token":"rt-1","scope":"https://www.googleapis.com/auth/userinfo.email","token_type":"Bearer"}"#),
                Some("norefresh") => MockResponse::json(200, &format!(r#"{{"access_token":"at-1","expires_in":3599,"scope":"{scope}","token_type":"Bearer"}}"#)),
                Some("mac") => MockResponse::json(200, &format!(r#"{{"access_token":"at-1","expires_in":3599,"refresh_token":"rt-1","scope":"{scope}","token_type":"mac"}}"#)),
                _ => MockResponse::json(400, r#"{"error":"invalid_grant","error_description":"Bad Request"}"#),
            }
        });
        let cancel = CancelToken::new();
        let verifier = SecretString::new("verifier-123".into());
        let exchange = |config: &OAuthClientConfig, code: &str| {
            exchange_authorization_code(config, code, "http://127.0.0.1:5/callback", &verifier, 1000, &cancel)
        };
        let granted = exchange(&config(Some(&server), Some("shh-secret")), "ok").unwrap();
        assert_eq!(granted.access_token.as_str(), "at-1");
        assert_eq!(granted.refresh_token.as_str(), "rt-1");
        assert_eq!(granted.expires_at_unix, 4599);
        let sent = server.requests().pop().unwrap();
        assert_eq!((sent.method.as_str(), sent.path()), ("POST", "/token"));
        assert_eq!(sent.header("content-type"), Some("application/x-www-form-urlencoded"));
        assert_eq!(sent.header("user-agent"), Some("MakepadMail/0.1"));
        for (key, value) in [
            ("grant_type", "authorization_code"),
            ("code", "ok"),
            ("client_id", "client-1.apps.googleusercontent.com"),
            ("redirect_uri", "http://127.0.0.1:5/callback"),
            ("code_verifier", "verifier-123"),
            ("client_secret", "shh-secret"),
        ] {
            assert_eq!(sent.field(key).as_deref(), Some(value), "{key}");
        }
        exchange(&config(Some(&server), None), "ok").unwrap();
        assert_eq!(server.requests().pop().unwrap().field("client_secret"), None, "no secret configured, none sent");
        let public = config(Some(&server), None);
        assert_eq!(exchange(&public, "noscope").err(), Some(OAuthError::MissingRequiredScope));
        assert_eq!(exchange(&public, "norefresh").err(), Some(OAuthError::MissingRefreshToken));
        assert!(matches!(exchange(&public, "mac"), Err(OAuthError::InvalidResponse(_))));
        assert_eq!(exchange(&public, "used").err(), Some(OAuthError::InvalidGrant("invalid_grant".into())));
        let shown = format!("{granted:?}");
        assert!(!shown.contains("at-1") && !shown.contains("rt-1"), "{shown}");
    }

    #[test]
    fn exchange_requires_the_selected_grant_and_rejects_redirects_and_invalid_fields() {
        let server = MockServer::start(|request| {
            let code = request.field("code").unwrap();
            let extra = match code.as_str() {
                "redirect" => return MockResponse::json(302, "{}").header("Location", "/elsewhere"),
                "bad-client" => return MockResponse::json(401, r#"{"error":"invalid_client"}"#),
                "hidden" => return MockResponse::json(403, r#"{"error":"secret_error","error_description":"secret-text"}"#),
                "malformed" => return MockResponse::json(200, "{"),
                "no-token" => return MockResponse::json(200, r#"{"token_type":"Bearer"}"#),
                "wrong-scope" => r#""scope":"https://www.googleapis.com/auth/gmail.modify""#,
                "no-scope" => r#""scope":null"#,
                "zero" => r#""expires_in":0"#,
                "negative" => r#""expires_in":-2"#,
                "fraction" => r#""expires_in":0.1"#,
                "overflow" => r#""expires_in":9223372036854775807"#,
                _ => r#""scope":"https://mail.google.com/""#,
            };
            MockResponse::json(200, &format!(
                r#"{{"token_type":"Bearer","access_token":"sample","refresh_token":"refresh",{extra}}}"#
            ))
        });
        let mut client = config(Some(&server), None);
        client.transport = Transport::GmailSmtpImap;
        let flow = PendingAuthFlow::start(&client, None).unwrap();
        let exchange = |code: &str| exchange_authorization_code(
            &client, code, &flow.redirect_uri, &flow.pkce.verifier, 1000, &CancelToken::new(),
        );
        let granted = exchange("full").unwrap();
        assert_eq!(granted.scope, FULL_MAIL_SCOPE);
        assert_eq!(granted.expires_at_unix, 4600);
        let sent = server.requests().pop().unwrap();
        assert_eq!(sent.field("redirect_uri").as_deref(), Some(flow.redirect_uri.as_str()));
        assert!(sent.field("code_verifier").as_deref() == Some(flow.pkce.verifier.as_str()));
        assert!(matches!(exchange("wrong-scope"), Err(OAuthError::MissingRequiredScope)));
        assert!(matches!(exchange("bad-client"), Err(OAuthError::InvalidClient)));
        let failure = exchange("hidden").unwrap_err();
        assert!(!format!("{failure:?} {failure}").contains("secret"));
        for code in ["malformed", "no-token", "zero", "negative", "fraction", "overflow"] {
            assert!(matches!(exchange(code), Err(OAuthError::InvalidResponse(_))));
        }
        assert!(matches!(exchange("no-scope"), Err(OAuthError::MissingRequiredScope)));
        assert!(exchange("redirect").is_err());
        assert_eq!(server.requests().len(), 12);
        assert!(server.requests().iter().all(|request| request.path() == "/token"));
    }

    #[test]
    fn lost_scope_or_explicitly_empty_refresh_is_never_used() {
        let server = MockServer::start(|request| {
            let extra = match request.field("refresh_token").as_deref() {
                Some("empty-refresh") => r#""refresh_token":"""#,
                Some("empty-scope") => r#""scope":"""#,
                _ => r#""scope":"https://www.googleapis.com/auth/gmail.modify""#,
            };
            MockResponse::json(200, &format!(r#"{{"access_token":"new","token_type":"Bearer",{extra}}}"#))
        });
        let mut client = config(Some(&server), None);
        client.transport = Transport::GmailSmtpImap;
        for token in ["empty-scope", "downgraded", "empty-refresh", "missing-on-restore"] {
            let mut initial = tokens("old", token, 0);
            if token != "missing-on-restore" {
                initial.scope = FULL_MAIL_SCOPE.to_owned();
            }
            let store = Arc::new(MemoryCredentialStore::new());
            let manager = TokenManager::new("a@example.test".into(), client.clone(), store.clone(), initial);
            let result = manager.valid_access_token(&CancelToken::new());
            if token == "empty-refresh" {
                assert!(matches!(result, Err(GmailError::Unavailable(_))));
            } else {
                assert!(matches!(result, Err(GmailError::AuthRequired(_))));
                assert!(manager.is_reauth_required());
            }
            assert!(load_tokens(&*store, manager.email()).unwrap().is_none());
        }
        assert_eq!(server.count("POST", "/token"), 3);
        for invalid in [tokens("", "rt", 10), tokens("at\n", "rt", 10), tokens("at", " ", 10), tokens("at", "rt", -1)] {
            assert!(OAuthTokens::from_json(invalid.to_secret_json().as_str().as_bytes()).is_err());
        }
    }

    #[test]
    fn unsaved_rotation_retries_storage_without_reusing_the_old_grant() {
        struct RetryStore {
            inner: MemoryCredentialStore,
            blocked: AtomicBool,
        }
        impl CredentialStore for RetryStore {
            fn get(&self, key: &str) -> Result<Option<SecretBytes>, CredentialError> {
                self.inner.get(key)
            }
            fn set(&self, key: &str, bytes: &[u8]) -> Result<(), CredentialError> {
                if self.blocked.load(Ordering::Acquire) {
                    return Err(CredentialError::AccessDenied("locked".into()));
                }
                self.inner.set(key, bytes)
            }
            fn delete(&self, key: &str) -> Result<(), CredentialError> {
                self.inner.delete(key)
            }
        }
        let server = MockServer::start(|_| MockResponse::json(
            200, r#"{"access_token":"updated","refresh_token":"rotated","token_type":"Bearer"}"#,
        ));
        let dir = crate::gmail::testutil::TempDir::new("refresh");
        let store = Arc::new(RetryStore { inner: MemoryCredentialStore::new(), blocked: AtomicBool::new(false) });
        let accounts = AccountConfigStore::new(dir.path().join("accounts.json"));
        let cancel = CancelToken::new();
        let attempt = accounts.preflight(&*store).unwrap();
        let config = config(Some(&server), None);
        let account = SavedAccount {
            email: "a@example.test".into(), client_id: config.client_id.clone(), ..Default::default()
        };
        let old = tokens("before", "original", 0);
        let saved = accounts.commit_sign_in(&*store, attempt, account, &old, None, &cancel).unwrap();
        let manager = TokenManager::for_account(&accounts, &saved, config, store.clone(), old);
        store.blocked.store(true, Ordering::Release);
        for _ in 0..2 {
            assert!(matches!(manager.valid_access_token(&cancel), Err(GmailError::Terminal(_))));
        }
        assert_eq!(manager.current_refresh_token().unwrap().as_str(), "rotated");
        assert_eq!(accounts.load_tokens(&*store, &saved).unwrap().unwrap().refresh_token.as_str(), "original");
        store.blocked.store(false, Ordering::Release);
        assert_eq!(manager.valid_access_token(&cancel).unwrap().as_str(), "updated");
        assert_eq!(accounts.load_tokens(&*store, &saved).unwrap().unwrap().refresh_token.as_str(), "rotated");
        assert_eq!(server.count("POST", "/token"), 1);
    }

    #[test]
    fn token_manager_single_flight_refresh_and_rotation() {
        let posts = Arc::new(AtomicUsize::new(0));
        let counted = posts.clone();
        let server = MockServer::start(move |request| {
            counted.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request.field("grant_type").as_deref(), Some("refresh_token"));
            assert_eq!(request.field("refresh_token").as_deref(), Some("rt-old"));
            // Long enough for every caller to arrive during the refresh.
            std::thread::sleep(Duration::from_millis(80));
            MockResponse::json(200, r#"{"access_token":"at-new","expires_in":3600,"refresh_token":"rt-rotated","token_type":"Bearer"}"#)
        });
        let store = Arc::new(MemoryCredentialStore::new());
        let manager = Arc::new(TokenManager::with_clock(
            "user@gmail.com".into(),
            config(Some(&server), None),
            store.clone(),
            tokens("at-old", "rt-old", 10_000 + 100),
            Box::new(|| 10_000),
        ));
        let callers: Vec<_> = (0..8)
            .map(|_| {
                let manager = manager.clone();
                std::thread::spawn(move || manager.valid_access_token(&CancelToken::new()))
            })
            .collect();
        for caller in callers {
            assert_eq!(caller.join().unwrap().unwrap().as_str(), "at-new", "every caller gets the new token");
        }
        assert_eq!(posts.load(Ordering::SeqCst), 1, "exactly one refresh for eight callers");
        let saved = load_tokens(&*store, "user@gmail.com").unwrap().unwrap();
        assert_eq!(saved.refresh_token.as_str(), "rt-rotated", "the rotated refresh token is stored");
        assert_eq!(saved.access_token.as_str(), "at-new");
        assert_eq!(saved.expires_at_unix, 13_600);
        assert_eq!(saved.scope, GMAIL_SCOPES, "the scope is kept when Google does not repeat it");
        assert_eq!(manager.current_refresh_token().unwrap().as_str(), "rt-rotated");
        // A 401 for the old token is answered with the token already rotated to.
        assert_eq!(manager.refresh_after_401("at-old", &CancelToken::new()).unwrap().as_str(), "at-new");
        assert_eq!(posts.load(Ordering::SeqCst), 1, "no second refresh for a stale 401");
        let cancelled = CancelToken::new();
        cancelled.cancel();
        assert_eq!(manager.refresh_after_401("at-new", &cancelled), Err(GmailError::Cancelled));
    }

    #[test]
    fn short_grants_and_transient_failures_are_shared() {
        let now = Arc::new(std::sync::atomic::AtomicI64::new(1000));
        let clock = now.clone();
        let server = MockServer::start(|_| MockResponse::json(200, r#"{"access_token":"short","expires_in":30,"token_type":"Bearer"}"#));
        let store = Arc::new(MemoryCredentialStore::new());
        let manager = TokenManager::with_clock("a".into(), config(Some(&server), None), store.clone(), tokens("old", "rt", 0),
            Box::new(move || clock.load(Ordering::Relaxed)));
        let cancel = CancelToken::new();
        assert_eq!(manager.valid_access_token(&cancel).unwrap().as_str(), "short");
        now.store(1014, Ordering::Relaxed);
        assert_eq!(manager.valid_access_token(&cancel).unwrap().as_str(), "short");
        assert_eq!(server.count("POST", "/token"), 1);
        assert_eq!(load_tokens(&*store, "a").unwrap().unwrap().refresh_margin_secs, 15);
        now.store(1015, Ordering::Relaxed);
        manager.valid_access_token(&cancel).unwrap();
        assert_eq!(server.count("POST", "/token"), 2);
        let offline = MockServer::start(|_| MockResponse::json(503, "{}"));
        let manager = TokenManager::with_clock("a".into(), config(Some(&offline), None), store, tokens("old", "rt", 0), Box::new(|| 1000));
        for _ in 0..4 {
            assert!(matches!(manager.valid_access_token(&cancel), Err(GmailError::Unavailable(_))));
        }
        assert_eq!(offline.count("POST", "/token"), 1);
    }

    #[test]
    fn token_retry_after_is_shared_until_the_fake_clock_reaches_the_deadline() {
        let now = Arc::new(std::sync::atomic::AtomicI64::new(1000));
        let clock = now.clone();
        let posts = AtomicUsize::new(0);
        let server = MockServer::start(move |_| {
            if posts.fetch_add(1, Ordering::Relaxed) == 0 {
                MockResponse::json(429, "{}").header("Retry-After", "600")
            } else {
                MockResponse::json(200, r#"{"access_token":"new","token_type":"Bearer"}"#)
            }
        });
        let manager = TokenManager::with_clock(
            "a@example.test".into(), config(Some(&server), None), Arc::new(MemoryCredentialStore::new()),
            tokens("old", "rt", 0), Box::new(move || clock.load(Ordering::Relaxed)),
        );
        let cancel = CancelToken::new();
        for time in [1000, 1000, 1599] {
            now.store(time, Ordering::Relaxed);
            assert!(matches!(manager.valid_access_token(&cancel), Err(GmailError::Unavailable(_))));
        }
        assert_eq!(server.count("POST", "/token"), 1);
        now.store(1600, Ordering::Relaxed);
        assert_eq!(manager.valid_access_token(&cancel).unwrap().as_str(), "new");
        assert_eq!(manager.current_refresh_token().unwrap().as_str(), "rt");
        assert_eq!(server.count("POST", "/token"), 2);
        now.store(1200, Ordering::Relaxed);
        manager.valid_access_token(&cancel).unwrap();
        assert_eq!(server.count("POST", "/token"), 3, "a backwards clock invalidates a cached lifetime");
    }

    #[test]
    fn token_manager_invalid_grant_latches_circuit_breaker() {
        let server = MockServer::start(|_| MockResponse::json(400, r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#));
        let manager = TokenManager::with_clock(
            "user@gmail.com".into(),
            config(Some(&server), None),
            Arc::new(MemoryCredentialStore::new()),
            tokens("at-old", "rt-old", 0),
            Box::new(|| 10_000),
        );
        let cancel = CancelToken::new();
        assert!(!manager.is_reauth_required());
        assert!(matches!(manager.valid_access_token(&cancel), Err(GmailError::AuthRequired(_))));
        assert_eq!(server.count("POST", "/token"), 1);
        for _ in 0..5 {
            assert!(matches!(manager.valid_access_token(&cancel), Err(GmailError::AuthRequired(_))));
        }
        assert!(matches!(manager.refresh_after_401("at-old", &cancel), Err(GmailError::AuthRequired(_))));
        assert_eq!(server.count("POST", "/token"), 1, "no request after the breaker latched");
        assert!(manager.is_reauth_required());
    }

    #[test]
    fn revoke_posts_token_form_encoded() {
        let server = MockServer::start(|request| {
            MockResponse::json(if request.field("token").as_deref() == Some("rt/1+x") { 200 } else { 400 }, "{}")
        });
        let endpoints = config(Some(&server), None).endpoints;
        revoke_token(&endpoints, &SecretString::new("rt/1+x".into()), &CancelToken::new()).unwrap();
        let sent = server.requests().pop().unwrap();
        assert_eq!((sent.method.as_str(), sent.path()), ("POST", "/revoke"));
        assert_eq!(sent.body_text(), "token=rt%2F1%2Bx", "form-encoded");
        assert_eq!(sent.header("content-type"), Some("application/x-www-form-urlencoded"));
        assert_eq!(sent.header("user-agent"), Some("MakepadMail/0.1"));
        assert!(revoke_token(&endpoints, &SecretString::new("other".into()), &CancelToken::new()).is_err());
    }
}
