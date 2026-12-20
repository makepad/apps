//! Gmail REST and Google account identity, each one hop over HTTPS with the
//! account's bearer token, inside the quota and behind the shared backoff.
use super::{
    encoding::percent_encode,
    oauth::{unix_now, TokenManager, MAIL_USER_AGENT},
    parse::{self, HistoryPage, LabelMap, MessageListPage, Profile},
    rate_limit::{
        classify_google_http_error, jitter, next_delay, parse_retry_after, BackoffPolicy, ErrorClass, QuotaLimiter,
        DAILY_QUOTA_PAUSE, MAX_ATTEMPTS, MESSAGE_GET_UNITS,
    },
    GmailError,
};
use crate::credentials::SecretString;
use makepad_network::blocking_http::{request_no_redirect, CancelToken, Error as HttpError, Limits, Request};
use makepad_strict_json::{obj, Value};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

pub const GMAIL_API_BASE: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const MIB: usize = 1024 * 1024;

#[derive(Clone, Debug)]
pub struct GmailEndpoints {
    /// `…/gmail/v1/users/me`, without a trailing slash.
    pub api_base: String,
}

impl Default for GmailEndpoints {
    fn default() -> Self {
        Self { api_base: GMAIL_API_BASE.into() }
    }
}

enum Resource {
    Mail(String),
    UserInfo,
}

struct Call<'a> {
    /// A JSON body makes it a POST.
    post: Option<&'a [u8]>,
    resource: Resource,
    /// Gmail quota units.
    cost: u32,
    max_body: usize,
    /// Whether running it twice is harmless. A send is not.
    idempotent: bool,
}

/// What every request of one account shares: its quota, the pause Google
/// asked for, and the daily limit.
struct Pacing {
    quota: QuotaLimiter,
    backoff: BackoffPolicy,
    daily_pause: Mutex<Option<Instant>>,
}

pub struct GmailClient {
    endpoints: GmailEndpoints,
    tokens: Arc<TokenManager>,
    pacing: Arc<Pacing>,
    interactive: bool,
    cancel: CancelToken,
    /// The account's own token, when this client is a view of it with a
    /// token of its own ([`GmailClient::with_cancel`]).
    account_cancel: Option<CancelToken>,
    #[cfg(test)]
    pub(super) imap_fixture: Option<Arc<super::xoauth2::Endpoint>>,
}

impl GmailClient {
    pub fn new(endpoints: GmailEndpoints, tokens: Arc<TokenManager>, cancel: CancelToken) -> Self {
        Self::with_pacing(endpoints, tokens, cancel, QuotaLimiter::default(), BackoffPolicy::default())
    }
    pub fn with_pacing(
        endpoints: GmailEndpoints,
        tokens: Arc<TokenManager>,
        cancel: CancelToken,
        quota: QuotaLimiter,
        backoff: BackoffPolicy,
    ) -> Self {
        let pacing = Arc::new(Pacing { quota, backoff, daily_pause: Mutex::new(None) });
        Self { endpoints, tokens, pacing, interactive: false, cancel, account_cancel: None, #[cfg(test)] imap_fixture: None }
    }
    /// The same account, quota, backoff and sign-in under one more cancel
    /// token: `cancel` stops this view's requests and waits at once, also
    /// one in flight, and leaves the account's other requests alone. The
    /// account's own token still ends them between two steps.
    pub fn with_cancel(&self, cancel: CancelToken) -> Self {
        Self {
            endpoints: self.endpoints.clone(),
            tokens: self.tokens.clone(),
            pacing: self.pacing.clone(),
            interactive: false,
            cancel,
            account_cancel: Some(self.account_cancel.clone().unwrap_or_else(|| self.cancel.clone())),
            #[cfg(test)]
            imap_fixture: self.imap_fixture.clone(),
        }
    }
    /// Only this view can spend the reserved burst. Keep sync readers
    /// waiting across retries and any separate requests for body parts.
    pub(super) fn with_interactive_read<T>(&self, cancel: CancelToken, read: impl FnOnce(&Self) -> T) -> T {
        let _priority = self.pacing.quota.interactive_read();
        let mut client = self.with_cancel(cancel);
        client.interactive = true;
        read(&client)
    }
    pub fn tokens(&self) -> &Arc<TokenManager> {
        &self.tokens
    }
    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }
    pub(super) fn cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.account_cancel.as_ref().is_some_and(CancelToken::is_cancelled)
    }
    /// Whether requests are waiting out a rate limit right now.
    pub fn is_backing_off(&self) -> bool {
        self.pacing.backoff.is_active()
    }
    fn daily_pause(&self) -> Option<Instant> {
        let mut pause = self.pacing.daily_pause.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if pause.is_some_and(|until| until <= Instant::now()) {
            *pause = None;
        }
        *pause
    }

    fn request(&self, call: &Call<'_>, token: &SecretString) -> Result<Request, HttpError> {
        let url = match &call.resource {
            Resource::Mail(path) => format!("{}{path}", self.endpoints.api_base),
            Resource::UserInfo => {
                #[cfg(not(test))]
                let origin = "https://openidconnect.googleapis.com";
                #[cfg(test)]
                let origin = self.tokens.endpoints().token_url.strip_suffix("/token").expect("mock token endpoint");
                format!("{origin}/v1/userinfo")
            }
        };
        #[cfg(test)]
        assert!(super::testutil::is_loopback(&url), "tests may only dial the synthetic provider");
        let request = match call.post {
            Some(body) => Request::post(url).json_body(body.to_vec())?,
            None => Request::get(url),
        };
        Ok(request
            .user_agent(MAIL_USER_AGENT)?
            .header("Accept", "application/json")?
            .bearer(token.as_str())?
            .limits(Limits { max_body_bytes: call.max_body, ..Limits::default() })
            .cancel_token(self.cancel.clone()))
    }

    /// Count one failed try; pause every request before the next, or give
    /// up after the last.
    fn retry(&self, attempt: &mut u32, retry_after: Option<std::time::Duration>, why: &str) -> Result<(), GmailError> {
        *attempt += 1;
        self.pacing.backoff.pause_all(next_delay(*attempt - 1, retry_after, jitter()));
        if *attempt >= MAX_ATTEMPTS {
            return Err(GmailError::Unavailable(why.to_owned()));
        }
        Ok(())
    }

    fn execute(&self, call: Call<'_>) -> Result<Vec<u8>, GmailError> {
        let mut attempt = 0;
        let mut refreshed: Option<SecretString> = None;
        let mut retried_401 = false;
        loop {
            if self.cancelled() {
                return Err(GmailError::Cancelled);
            }
            if let Some(until) = self.daily_pause() {
                return Err(GmailError::QuotaPaused { until });
            }
            self.pacing.backoff.wait_if_needed(&self.cancel)?;
            let token = match refreshed.take() {
                Some(token) => token,
                None => match self.tokens.valid_access_token(&self.cancel) {
                    Ok(token) => token,
                    Err(GmailError::Unavailable(why)) => {
                        self.retry(&mut attempt, None, &why)?;
                        continue;
                    }
                    Err(error) => return Err(error),
                },
            };
            // Admit the call after a potentially slow token refresh, just
            // before sending. A call ahead of us may set a server pause.
            if self.interactive {
                self.pacing.quota.acquire(call.cost, &self.cancel)?;
            } else {
                self.pacing.quota.acquire_background(call.cost, &self.cancel)?;
            }
            if self.cancelled() || self.is_backing_off() || self.daily_pause().is_some() {
                continue;
            }
            let request = self.request(&call, &token).map_err(|error| GmailError::Protocol(error.to_string()))?;
            let response = match request_no_redirect(request) {
                Ok(response) => response,
                Err(HttpError::Cancelled) => return Err(GmailError::Cancelled),
                Err(error) => {
                    let transient =
                        matches!(error, HttpError::Connect | HttpError::Timeout | HttpError::Reset | HttpError::Io);
                    // After a connect failure nothing was sent, so even a send may go again.
                    if transient && (call.idempotent || error == HttpError::Connect) {
                        self.retry(&mut attempt, None, &error.to_string())?;
                        continue;
                    }
                    return Err(if transient {
                        GmailError::Unavailable("Gmail did not confirm the request. Check before trying again.".into())
                    } else {
                        GmailError::Protocol(error.to_string())
                    });
                }
            };
            if (200..300).contains(&response.status) {
                return Ok(response.body);
            }
            if !call.idempotent && (response.status >= 500 || response.status == 408) {
                if let Some(delay) = response.header("retry-after").and_then(|value| parse_retry_after(value, unix_now())) {
                    self.pacing.backoff.pause_all(delay);
                }
                return Err(GmailError::Unavailable("Gmail did not confirm the send. Check Sent.".into()));
            }
            match classify_google_http_error(response.status, &response.body) {
                ErrorClass::Unauthorized if !retried_401 => {
                    // One refresh and one immediate retry; it is not a backoff attempt.
                    retried_401 = true;
                    refreshed = Some(self.tokens.refresh_after_401(token.as_str(), &self.cancel)?);
                }
                ErrorClass::Unauthorized => {
                    let reason = "Gmail no longer accepts this sign-in";
                    self.tokens.require_reauth(reason);
                    return Err(GmailError::AuthRequired(reason.into()));
                }
                ErrorClass::NotFound => return Err(GmailError::NotFound),
                ErrorClass::Retryable => {
                    let retry_after = response.header("retry-after").and_then(|value| parse_retry_after(value, unix_now()));
                    self.retry(&mut attempt, retry_after, &format!("Gmail is busy (HTTP {})", response.status))?;
                }
                ErrorClass::QuotaPause => {
                    let until = Instant::now() + DAILY_QUOTA_PAUSE;
                    *self.pacing.daily_pause.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(until);
                    return Err(GmailError::QuotaPaused { until });
                }
                ErrorClass::Terminal(text) => return Err(GmailError::Terminal(text)),
            }
        }
    }

    fn get(&self, path: String, cost: u32, max_body: usize) -> Result<Vec<u8>, GmailError> {
        self.execute(Call { post: None, resource: Resource::Mail(path), cost, max_body, idempotent: true })
    }

    /// Ask Google for the verified address belonging to this access token.
    pub(crate) fn verified_email(&self) -> Result<String, GmailError> {
        let body = self.execute(Call { post: None, resource: Resource::UserInfo, cost: 1, max_body: MIB, idempotent: true })?;
        let info = parse::parse_json(&body).map_err(GmailError::Protocol)?;
        if info.get("email_verified").and_then(Value::as_bool) != Some(true) {
            return Err(GmailError::Terminal("Google did not confirm a verified email address.".into()));
        }
        info.get("email").and_then(Value::as_str).map(str::to_owned)
            .ok_or_else(|| GmailError::Protocol("Missing Google account address".into()))
    }

    /// The account's address and the history position to sync from.
    pub fn get_profile(&self) -> Result<Profile, GmailError> {
        parse::parse_profile(&self.get("/profile".into(), 1, MIB)?).map_err(GmailError::Protocol)
    }
    pub fn list_labels(&self) -> Result<LabelMap, GmailError> {
        parse::parse_labels(&self.get("/labels".into(), 1, MIB)?).map_err(GmailError::Protocol)
    }
    /// One page of message ids, newest first, without Spam and Trash.
    pub fn list_messages(&self, page_token: Option<&str>) -> Result<(Vec<String>, Option<String>), GmailError> {
        self.list_messages_page(None, None, 100, page_token).map(|page| (page.ids, page.next_page_token))
    }
    /// One page of at most `max_results` (1 to 500) message ids, newest
    /// first, without Spam and Trash. `label_id` keeps it to one label
    /// (`INBOX`, `SENT`) and `q` to what a Gmail search finds, so a date
    /// range is cut on the server (`after:… before:…`).
    pub fn list_messages_page(
        &self,
        label_id: Option<&str>,
        q: Option<&str>,
        max_results: u32,
        page_token: Option<&str>,
    ) -> Result<MessageListPage, GmailError> {
        let mut path = format!("/messages?maxResults={}&includeSpamTrash=false", max_results.clamp(1, 500));
        if let Some(label) = label_id {
            path.push_str(&format!("&labelIds={}", percent_encode(label)));
        }
        if let Some(q) = q.filter(|q| !q.trim().is_empty()) {
            path.push_str(&format!("&q={}", percent_encode(q)));
        }
        if let Some(token) = page_token {
            path.push_str(&format!("&pageToken={}", percent_encode(token)));
        }
        parse::parse_message_list_page(&self.get(path, 5, 2 * MIB)?).map_err(GmailError::Protocol)
    }
    /// How many messages carry `label_id` (`INBOX`), exactly.
    pub fn get_label_total(&self, label_id: &str) -> Result<u64, GmailError> {
        parse::parse_label_total(&self.get(format!("/labels/{}", percent_encode(label_id)), 1, MIB)?).map_err(GmailError::Protocol)
    }
    /// One page of changes since `start_history_id`. `HistoryExpired` when
    /// Gmail no longer keeps that position.
    pub fn list_history(&self, start_history_id: &str, page_token: Option<&str>) -> Result<HistoryPage, GmailError> {
        let mut path = format!(
            "/history?startHistoryId={}&maxResults=100&historyTypes=messageAdded&historyTypes=messageDeleted&historyTypes=labelAdded&historyTypes=labelRemoved",
            percent_encode(start_history_id)
        );
        if let Some(token) = page_token {
            path.push_str(&format!("&pageToken={}", percent_encode(token)));
        }
        match self.get(path, 2, 4 * MIB) {
            Ok(body) => parse::parse_history(&body).map_err(GmailError::Protocol),
            Err(GmailError::NotFound) => Err(GmailError::HistoryExpired),
            Err(error) => Err(error),
        }
    }
    /// The `format=metadata` JSON of one message.
    pub fn get_metadata(&self, id: &str) -> Result<Vec<u8>, GmailError> {
        self.get(
            format!(
                "/messages/{}?format=metadata&metadataHeaders=From&metadataHeaders=To&metadataHeaders=Cc&metadataHeaders=Subject&metadataHeaders=Date&metadataHeaders=Message-ID&metadataHeaders=Reply-To&metadataHeaders=References&metadataHeaders=Sender&metadataHeaders=Return-Path&metadataHeaders=List-Id&metadataHeaders=List-Unsubscribe&metadataHeaders=Precedence&metadataHeaders=Auto-Submitted",
                percent_encode(id)
            ),
            MESSAGE_GET_UNITS,
            MIB,
        )
    }
    /// List envelope and attachment descriptors. Select every supported MIME
    /// level explicitly so inline data is never transferred, even in nested parts.
    pub fn get_list_message(&self, id: &str) -> Result<Vec<u8>, GmailError> {
        static FIELDS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let fields = FIELDS.get_or_init(|| {
            let part = "mimeType,filename,body(size,attachmentId)";
            let mut fields = part.to_owned();
            for _ in 0..parse::MAX_PART_DEPTH {
                fields = format!("{part},parts({fields})");
            }
            percent_encode(&format!("id,threadId,labelIds,snippet,internalDate,payload(headers,{fields})"))
        });
        self.get(format!("/messages/{}?fields={fields}&format=full", percent_encode(id)), MESSAGE_GET_UNITS, MIB)
    }
    pub fn get_label_ids(&self, id: &str) -> Result<Vec<String>, GmailError> {
        let json = self.get(format!("/messages/{}?format=minimal&fields=id,labelIds", percent_encode(id)), MESSAGE_GET_UNITS, MIB)?;
        let value = parse::parse_json(&json).map_err(GmailError::Protocol)?;
        if value.get("id").and_then(Value::as_str) != Some(id) {
            return Err(GmailError::Protocol("Unexpected Gmail message id".into()));
        }
        let labels = match value.get("labelIds") {
            Some(labels) => labels.as_arr().ok_or_else(|| GmailError::Protocol("Invalid Gmail label list".into()))?,
            None => &[],
        };
        labels.iter().map(|v| v.as_str().map(str::to_owned).ok_or_else(|| GmailError::Protocol("Invalid Gmail label id".into())))
            .collect()
    }
    /// The `format=full` JSON of one message: text and attachment descriptors.
    pub fn get_full(&self, id: &str) -> Result<Vec<u8>, GmailError> {
        self.get(format!("/messages/{}?format=full", percent_encode(id)), MESSAGE_GET_UNITS, 16 * MIB)
    }
    pub fn get_attachment(&self, message_id: &str, attachment_id: &str) -> Result<Vec<u8>, GmailError> {
        let body = self.get(
            format!("/messages/{}/attachments/{}", percent_encode(message_id), percent_encode(attachment_id)),
            5,
            36 * MIB,
        )?;
        parse::parse_attachment(&body).map_err(GmailError::Protocol)
    }
    pub fn modify(&self, id: &str, add: &[&str], remove: &[&str]) -> Result<(), GmailError> {
        let list = |ids: &[&str]| Value::Arr(ids.iter().map(|id| Value::Str((*id).to_owned())).collect());
        let body = obj(vec![("addLabelIds", list(add)), ("removeLabelIds", list(remove))]).to_json();
        self.execute(Call {
            post: Some(body.as_bytes()),
            resource: Resource::Mail(format!("/messages/{}/modify", percent_encode(id))),
            cost: 5,
            max_body: MIB,
            idempotent: true,
        })
        .map(|_| ())
    }
    pub fn trash(&self, id: &str) -> Result<(), GmailError> {
        self.execute(Call {
            post: Some(b"{}"),
            resource: Resource::Mail(format!("/messages/{}/trash", percent_encode(id))),
            cost: 5,
            max_body: MIB,
            idempotent: true,
        })
        .map(|_| ())
    }
    /// A positive Sent match resolves an interrupted submission. Absence can
    /// reflect indexing delay and never authorizes an automatic retry.
    pub fn sent_key(&self, message_id: &str) -> Result<Option<String>, GmailError> {
        let id = crate::mime::message_id_value(message_id).map_err(GmailError::Protocol)?;
        let query = format!("rfc822msgid:{id}");
        let page = self.list_messages_page(Some("SENT"), Some(&query), 2, None)?;
        match page.ids.as_slice() {
            [] => Ok(None),
            [key] if page.next_page_token.is_none() => Ok(Some(key.clone())),
            _ => Err(GmailError::Terminal("Multiple Sent copies match. Check Sent before proceeding.".into())),
        }
    }

    /// Send RFC 5322 text given as unpadded base64url; returns the new message's id.
    pub fn send(&self, raw_base64url: &str, thread_id: Option<&str>) -> Result<String, GmailError> {
        let mut fields = vec![("raw", Value::Str(raw_base64url.to_owned()))];
        if let Some(thread) = thread_id.filter(|thread| !thread.is_empty()) {
            fields.push(("threadId", Value::Str(thread.to_owned())));
        }
        let body = obj(fields).to_json();
        let answer = self.execute(Call {
            post: Some(body.as_bytes()),
            resource: Resource::Mail("/messages/send".into()),
            cost: 100,
            max_body: MIB,
            idempotent: false,
        })?;
        parse::parse_message_id(&answer).map_err(GmailError::Protocol)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::credentials::MemoryCredentialStore;
    use crate::gmail::oauth::{OAuthClientConfig, OAuthEndpoints, OAuthTokens, GMAIL_SCOPES};
    use crate::gmail::testutil::{MockRequest, MockResponse, MockServer};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    pub const API: &str = "/gmail/v1/users/me";

    /// A token manager whose refresh goes to the mock server's `/token`.
    pub fn test_tokens(server_url: &str, access: &str) -> Arc<TokenManager> {
        Arc::new(TokenManager::new(
            "user@gmail.com".into(),
            OAuthClientConfig {
                transport: crate::gmail::Transport::GmailRest,
                client_id: "client-1".into(),
                client_secret: None,
                endpoints: OAuthEndpoints {
                    auth_url: format!("{server_url}/auth"),
                    token_url: format!("{server_url}/token"),
                    revoke_url: format!("{server_url}/revoke"),
                },
            },
            Arc::new(MemoryCredentialStore::new()),
            OAuthTokens {
                access_token: SecretString::new(access.into()),
                refresh_token: SecretString::new("rt-1".into()),
                expires_at_unix: unix_now() + 3600,
                refresh_margin_secs: 300,
                scope: GMAIL_SCOPES.into(),
            },
        ))
    }

    /// A client of the mock server with backoff delays shrunk a thousandfold.
    pub fn test_client(server_url: &str, access: &str) -> Arc<GmailClient> {
        Arc::new(GmailClient::with_pacing(
            GmailEndpoints { api_base: format!("{server_url}{API}") },
            test_tokens(server_url, access),
            CancelToken::new(),
            QuotaLimiter::new(1_000_000.0, 1_000.0),
            BackoffPolicy::with_time_scale(0.001),
        ))
    }

    pub fn token_grant(access: &str) -> MockResponse {
        MockResponse::json(200, &format!(r#"{{"access_token":"{access}","expires_in":3600,"token_type":"Bearer"}}"#))
    }

    fn bearer(request: &MockRequest) -> &str {
        request.header("authorization").unwrap_or("")
    }

    const PROFILE: &str = r#"{"emailAddress":"user@gmail.com","messagesTotal":3,"historyId":"100"}"#;

    #[test]
    fn identity_requires_a_verified_address() {
        let server = MockServer::start(|request| {
            assert_eq!(request.path(), "/v1/userinfo");
            MockResponse::json(200, match bearer(request) {
                "Bearer unverified" => r#"{"email":"a@example.test","email_verified":false}"#,
                "Bearer absent" => r#"{"email":"a@example.test"}"#,
                "Bearer missing" => r#"{"email_verified":true}"#,
                _ => panic!("unexpected bearer"),
            })
        });
        for token in ["unverified", "absent", "missing"] {
            assert!(matches!(test_client(&server.url, token).verified_email(), Err(GmailError::Terminal(_) | GmailError::Protocol(_))));
        }
        assert_eq!(server.count("GET", "/v1/userinfo"), 3);
    }

    #[test]
    fn selected_message_and_body_parts_precede_queued_metadata() {
        let server = MockServer::start(|request| {
            if request.path().contains("/attachments/") {
                MockResponse::json(200, r#"{"size":3,"data":"YWJj"}"#)
            } else {
                MockResponse::json(200, "{}")
            }
        });
        let client = test_client(&server.url, "a");
        let older = client.with_cancel(CancelToken::new());
        let click = CancelToken::new();
        let ready = std::sync::Barrier::new(5);
        std::thread::scope(|scope| {
            client.with_interactive_read(click.clone(), |selected| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        ready.wait();
                        older.get_metadata("older").unwrap();
                    });
                }
                ready.wait();
                selected.get_full("selected").unwrap();
                assert_eq!(selected.get_attachment("selected", "part").unwrap(), b"abc");
                click.cancel();
                assert_eq!(selected.get_full("stale"), Err(GmailError::Cancelled));
            });
        });
        let requests = server.requests();
        assert_eq!(requests.len(), 6);
        assert!(requests[0].path().ends_with("/messages/selected"));
        assert!(requests[1].path().ends_with("/messages/selected/attachments/part"));
        assert!(requests[2..].iter().all(|request| request.path().ends_with("/messages/older")));
    }

    #[test]
    fn mock_server_401_refreshes_once_and_retries() {
        let server = MockServer::start(|request| match request.path() {
            "/token" => token_grant("at-new"),
            "/gmail/v1/users/me/profile" if bearer(request) == "Bearer at-new" => MockResponse::json(200, PROFILE),
            _ => MockResponse::json(401, r#"{"error":{"code":401,"message":"Invalid Credentials","status":"UNAUTHENTICATED"}}"#),
        });
        let client = test_client(&server.url, "at-stale");
        let profile = client.get_profile().unwrap();
        assert_eq!((profile.email.as_str(), profile.history_id.as_str()), ("user@gmail.com", "100"));
        let seen: Vec<String> = server.requests().iter().map(|r| format!("{} {} {}", r.method, r.path(), bearer(r))).collect();
        assert_eq!(
            seen,
            [
                "GET /gmail/v1/users/me/profile Bearer at-stale",
                "POST /token ",
                "GET /gmail/v1/users/me/profile Bearer at-new",
            ],
            "one refused call, one refresh, one retry with the new token"
        );
        client.get_profile().unwrap();
        assert_eq!(server.count("POST", "/token"), 1, "the new token is reused");

        // A token that is refused again after the refresh needs a new sign-in.
        let server = MockServer::start(|request| match request.path() {
            "/token" => token_grant("at-new"),
            _ => MockResponse::json(401, "{}"),
        });
        let client = test_client(&server.url, "at-stale");
        assert!(matches!(client.get_profile(), Err(GmailError::AuthRequired(_))));
        assert_eq!((server.count("GET", API), server.count("POST", "/token")), (2, 1), "at most one retry");
        assert!(client.tokens().is_reauth_required(), "the breaker is latched");
        assert!(matches!(client.list_labels(), Err(GmailError::AuthRequired(_))));
        assert_eq!(server.requests().len(), 3, "and nothing is sent after it");
    }

    #[test]
    fn mock_server_429_respects_retry_after_and_recovers() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let server = MockServer::start(move |_| match counted.fetch_add(1, Ordering::SeqCst) {
            0 => MockResponse::json(429, r#"{"error":{"code":429,"message":"Too many requests"}}"#).header("Retry-After", "20"),
            _ => MockResponse::json(200, PROFILE),
        });
        let client = test_client(&server.url, "at-1");
        let began = Instant::now();
        client.get_profile().unwrap();
        // Retry-After of 20 s at the test's 1/1000 time scale.
        assert!(began.elapsed() >= Duration::from_millis(19), "waited for Retry-After: {:?}", began.elapsed());
        assert!(!client.is_backing_off());
        let requests = server.requests();
        assert_eq!(requests.len(), 2, "one retry");
        for request in &requests {
            assert_eq!(request.header("user-agent"), Some("MakepadMail/0.1"));
            assert_eq!(request.header("accept"), Some("application/json"));
            assert_eq!(bearer(request), "Bearer at-1");
        }

        // A server that stays down is tried four times, then reported.
        let server = MockServer::start(|_| MockResponse::json(503, "{}"));
        let client = test_client(&server.url, "at-1");
        assert!(matches!(client.get_profile(), Err(GmailError::Unavailable(_))));
        assert_eq!(server.requests().len(), 4, "four attempts");
        // A send is never repeated when the server may have acted on it.
        assert!(matches!(client.send("cmF3", Some("t1")), Err(GmailError::Unavailable(_))));
        assert_eq!(server.count("POST", API), 1, "one send attempt");
        let sent = server.requests().pop().unwrap();
        assert_eq!(sent.body_text(), r#"{"raw":"cmF3","threadId":"t1"}"#);
        assert_eq!(sent.header("content-type"), Some("application/json"));

        // Rate-limit reasons retry; the daily limit pauses without another request; a disabled API is final.
        let reason = |reason: &str| format!(r#"{{"error":{{"code":403,"message":"Refused","errors":[{{"reason":"{reason}"}}]}}}}"#);
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let limited = reason("userRateLimitExceeded");
        let server = MockServer::start(move |_| match counted.fetch_add(1, Ordering::SeqCst) {
            0 => MockResponse::json(403, &limited),
            _ => MockResponse::json(200, r#"{"labels":[]}"#),
        });
        assert!(test_client(&server.url, "at-1").list_labels().unwrap().is_empty());
        assert_eq!(server.requests().len(), 2, "a rate-limited 403 is retried");
        let daily = reason("dailyLimitExceeded");
        let server = MockServer::start(move |_| MockResponse::json(403, &daily));
        let client = test_client(&server.url, "at-1");
        assert!(matches!(client.get_profile(), Err(GmailError::QuotaPaused { .. })));
        assert!(matches!(client.get_profile(), Err(GmailError::QuotaPaused { .. })));
        assert_eq!(server.requests().len(), 1, "the daily limit is not hammered");
        let disabled = reason("accessNotConfigured");
        let server = MockServer::start(move |_| MockResponse::json(403, &disabled));
        assert!(matches!(test_client(&server.url, "at-1").get_profile(), Err(GmailError::Terminal(_))));
        assert_eq!(server.requests().len(), 1, "a disabled API is not retried");
        let server = MockServer::start(|_| MockResponse::json(404, "{}"));
        let client = test_client(&server.url, "at-1");
        assert_eq!(client.get_metadata("gone").err(), Some(GmailError::NotFound));
        assert_eq!(client.list_history("5", None).err(), Some(GmailError::HistoryExpired));
    }

    #[test]
    fn last_retry_defers_every_caller_and_cancellation_remains_prompt() {
        let server = MockServer::start(|_| MockResponse::json(429, "{}").header("Retry-After", "600"));
        let client = test_client(&server.url, "a");
        let mut attempt = MAX_ATTEMPTS - 1;
        assert!(client.retry(&mut attempt, parse_retry_after("600", 0), "busy").is_err());
        assert!(client.is_backing_off());
        for _ in 0..2 {
            let cancel = CancelToken::new();
            let view = client.with_cancel(cancel.clone());
            assert!(view.is_backing_off());
            cancel.cancel();
            assert_eq!(view.list_labels(), Err(GmailError::Cancelled));
        }
        assert!(server.requests().is_empty());
    }

    #[test]
    fn list_messages_page_sends_q_label_and_parses_result_size_estimate() {
        let server = MockServer::start(|request| match request.path() {
            "/gmail/v1/users/me/messages" => MockResponse::json(
                200,
                r#"{"messages":[{"id":"m1","threadId":"t1"},{"id":"m2","threadId":"t1"}],"nextPageToken":"tok2","resultSizeEstimate":412}"#,
            ),
            "/gmail/v1/users/me/labels/INBOX" => MockResponse::json(200, r#"{"id":"INBOX","name":"INBOX","messagesTotal":50213,"threadsTotal":31000}"#),
            "/gmail/v1/users/me/messages/m1" => MockResponse::json(200, r#"{"id":"m1"}"#),
            _ => MockResponse::json(404, "{}"),
        });
        let client = test_client(&server.url, "at-1");
        let page = client.list_messages_page(Some("INBOX"), Some("after:1672444800 before:1704153600"), 500, None).unwrap();
        assert_eq!(page.ids, ["m1", "m2"]);
        assert_eq!((page.next_page_token.as_deref(), page.result_size_estimate), (Some("tok2"), Some(412)));
        // The range is cut on the server; an oversized page is brought back to Gmail's limit.
        client.list_messages_page(None, None, 9000, Some("tok2")).unwrap();
        assert_eq!(client.get_label_total("INBOX").unwrap(), 50213);
        client.get_metadata("m1").unwrap();
        let targets: Vec<String> = server.requests().iter().map(|request| request.target.clone()).collect();
        assert_eq!(
            targets[..3],
            [
                format!("{API}/messages?maxResults=500&includeSpamTrash=false&labelIds=INBOX&q=after%3A1672444800%20before%3A1704153600"),
                format!("{API}/messages?maxResults=500&includeSpamTrash=false&pageToken=tok2"),
                format!("{API}/labels/INBOX"),
            ]
        );
        for header in ["List-Id", "List-Unsubscribe", "Precedence", "Auto-Submitted", "Sender", "Return-Path", "Reply-To", "References"] {
            assert!(targets[3].contains(&format!("metadataHeaders={header}")), "metadata asks for {header}: {}", targets[3]);
        }

        // A view with its own cancel token shares the account's pacing and
        // stops alone: its requests end, the account's go on.
        let own = CancelToken::new();
        let view = client.with_cancel(own.clone());
        assert_eq!(view.get_label_total("INBOX").unwrap(), 50213);
        own.cancel();
        assert_eq!(view.get_label_total("INBOX").err(), Some(GmailError::Cancelled));
        assert_eq!(client.get_label_total("INBOX").unwrap(), 50213, "the account's client is not cancelled with its view");
        // The account's token ends a view of it too.
        let view = client.with_cancel(CancelToken::new());
        client.cancel_token().cancel();
        assert_eq!(view.get_label_total("INBOX").err(), Some(GmailError::Cancelled));
    }
}
