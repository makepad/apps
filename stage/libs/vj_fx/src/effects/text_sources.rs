//! The two text channels the VIEW fills itself: `rss` and `file`
//! (kinetic-text design section 3). Everything else in the feed comes from
//! the host; these two come from the request, so the gallery and a
//! thumbnail get them with no host at all.
//!
//! - `rss`: the feed at the document's `rss:` url (or the deck's own, a
//!   console override), fetched with the
//!   platform's `cx.http_request`, the reply arriving as
//!   `Event::NetworkResponses` (the view forwards it to
//!   [`TextSources::handle_event`]). Refreshed every ten minutes; a failed
//!   fetch retries after one. A redirect (301/302/303/307/308 with a
//!   `Location`) is followed, at most [`MAX_REDIRECTS`] hops, under the
//!   same channel. The transport refuses a body past [`MAX_BODY_BYTES`]
//!   while it downloads, so a wrong url cannot fill memory. The last good
//!   body is cached under `local/vjfx/text/<digest>.txt`, so a restart
//!   shows the headlines before the network answers. ANY feed reads:
//!   RSS, Atom, a JSON list or plain lines (`text_feed::feed_lines`).
//! - `file`: the lines of the document's `text_file:` — a sample text that
//!   ships in the binary (`resources/text/...`, [`bundled_text`]), else a
//!   path on disk (absolute; `resources/...` under the workspace root; anything
//!   else under the data root), re-read when its modification time
//!   changes, polled at most every two seconds of document time. A file is
//!   read up to [`MAX_FILE_BYTES`] (the read runs on the frame).
//!
//! Both land in the channel `text_feed::channel_key` names (`rss:<url>`,
//! `file:<path>`) as SHARED lines (`TextFeed::set_shared`), so re-setting
//! them every frame is a pointer compare.

use super::text_feed::{self, TextFeed, TextRequest};
use makepad_widgets::*;
use std::collections::HashMap;
use std::sync::Arc;

/// Seconds between two fetches of one feed.
pub const RSS_REFRESH_SECS: f64 = 600.0;
/// Seconds before a failed fetch is tried again.
pub const RSS_RETRY_SECS: f64 = 60.0;
/// Seconds of document time between two looks at a file's mtime.
pub const FILE_POLL_SECS: f64 = 2.0;
/// Bodies past this size are refused (a headline feed is kilobytes); the
/// transport stops reading at it.
pub const MAX_BODY_BYTES: usize = 4 << 20;
/// Redirect hops followed for one fetch.
pub const MAX_REDIRECTS: u32 = 5;
/// A text file is read up to this many bytes (its last, cut line dropped).
pub const MAX_FILE_BYTES: u64 = 4 << 20;

/// The sample texts that ship inside the binary, by the path a document
/// names them with. The seeded presets read these, so they show the same
/// words on every machine without touching the disk.
const BUNDLED_TEXTS: &[(&str, &str)] = &[
    ("resources/text/book.txt", include_str!("../../../../resources/text/book.txt")),
    ("resources/text/glyphs.txt", include_str!("../../../../resources/text/glyphs.txt")),
];

/// The bundled text a `text_file:` path names, if it names one
/// (`resources/text/book.txt`; `./` and backslashes tolerated).
pub fn bundled_text(path: &str) -> Option<&'static str> {
    let p = path.trim().replace('\\', "/");
    let p = p.trim_start_matches("./");
    BUNDLED_TEXTS.iter().find(|(k, _)| *k == p).map(|(_, v)| *v)
}

#[derive(Default)]
struct RssState {
    lines: Arc<Vec<String>>,
    /// The request in flight, if any.
    pending: Option<LiveId>,
    /// Wall seconds (app clock) of the next fetch; 0 = fetch now.
    next_fetch: f64,
    cache_read: bool,
    /// Where the next request goes when a redirect moved the feed; None =
    /// the document's url.
    target: Option<String>,
    /// Redirect hops taken toward `target`.
    hops: u32,
}

#[derive(Default)]
struct FileState {
    lines: Arc<Vec<String>>,
    #[cfg(not(target_arch = "wasm32"))]
    mtime: Option<std::time::SystemTime>,
    /// Document time of the last poll; None = never polled.
    last_poll: Option<f64>,
    /// The lines came from the bundled table (read once, never re-read).
    bundled: bool,
    /// The size warning was logged for this path.
    #[cfg(not(target_arch = "wasm32"))]
    warned: bool,
}

#[derive(Default)]
pub struct TextSources {
    rss: HashMap<String, RssState>,
    files: HashMap<String, FileState>,
}

impl TextSources {
    /// Make sure `req`'s channel is being filled and copy what is known into
    /// the feed. `wall` is the app clock (seconds), `doc_time` the document
    /// clock. Cheap when nothing is due.
    pub fn poll(&mut self, cx: &mut Cx, req: &TextRequest, wall: f64, doc_time: f64, feed: &mut TextFeed) {
        let Some(key) = text_feed::channel_key(req) else { return };
        match req.source.as_str() {
            "rss" => {
                let Some(url) = req.rss_url.as_deref().map(str::trim) else { return };
                let st = self.rss.entry(url.to_string()).or_default();
                if !st.cache_read {
                    st.cache_read = true;
                    if let Some(body) = read_cache(url) {
                        st.lines = Arc::new(text_feed::feed_lines(&body));
                    }
                }
                if st.pending.is_none() && wall >= st.next_fetch {
                    let id = LiveId::unique();
                    let fetch = st.target.clone().unwrap_or_else(|| url.to_string());
                    let mut request = HttpRequest::new(fetch, HttpMethod::GET);
                    request.set_header(
                        "Accept".into(),
                        "application/rss+xml, application/atom+xml, application/feed+json, application/json, text/xml, text/plain, */*".into(),
                    );
                    // The transport stops at the limit instead of buffering
                    // whatever the url serves.
                    request.set_max_response_body_bytes(MAX_BODY_BYTES as u64);
                    cx.http_request(id, request);
                    st.pending = Some(id);
                    // Until the reply lands, a stuck request must not block
                    // the next refresh forever.
                    st.next_fetch = wall + RSS_REFRESH_SECS;
                }
                if !st.lines.is_empty() {
                    feed.set_shared(&key, st.lines.clone(), 0.0);
                }
            }
            "file" => {
                let Some(path) = req.file_path.as_deref().map(str::trim) else { return };
                let st = self.files.entry(path.to_string()).or_default();
                let due = match st.last_poll {
                    None => true,
                    // The document clock restarts on a load: a clock that
                    // went backwards polls straight away.
                    Some(t) => doc_time < t || doc_time - t >= FILE_POLL_SECS,
                };
                if due {
                    st.last_poll = Some(doc_time);
                    read_file_if_changed(path, st);
                }
                if !st.lines.is_empty() {
                    feed.set_shared(&key, st.lines.clone(), 0.0);
                }
            }
            _ => {}
        }
    }

    /// Take the network replies addressed to our fetches. Returns true when
    /// a feed's lines changed or a redirect wants the next request now (the
    /// caller redraws).
    pub fn handle_event(&mut self, event: &Event, wall: f64) -> bool {
        let Event::NetworkResponses(responses) = event else { return false };
        let mut changed = false;
        for response in responses {
            let (id, result) = match response {
                NetworkResponse::HttpResponse { request_id, response } => {
                    (*request_id, Ok(response))
                }
                NetworkResponse::HttpError { request_id, error } => {
                    (*request_id, Err(error.message.clone()))
                }
                _ => continue,
            };
            let Some((url, st)) = self.rss.iter_mut().find(|(_, s)| s.pending == Some(id)) else {
                continue;
            };
            st.pending = None;
            // A moved feed: fetch where it went, now, under the same channel.
            if let Ok(r) = &result {
                if matches!(r.status_code, 301 | 302 | 303 | 307 | 308) {
                    let base = st.target.clone().unwrap_or_else(|| url.clone());
                    let next = location(&r.headers).and_then(|loc| resolve_url(&base, &loc));
                    match next {
                        Some(next) if st.hops < MAX_REDIRECTS => {
                            st.hops += 1;
                            st.target = Some(next);
                            st.next_fetch = 0.0;
                            changed = true;
                            continue;
                        }
                        Some(_) => log!("vjfx text: rss {url}: more than {MAX_REDIRECTS} redirects"),
                        None => log!("vjfx text: rss {url}: HTTP {} without a usable Location", r.status_code),
                    }
                    st.target = None;
                    st.hops = 0;
                    st.next_fetch = wall + RSS_RETRY_SECS;
                    continue;
                }
            }
            let body = result.and_then(|r| {
                if r.status_code != 200 {
                    return Err(format!("HTTP {}", r.status_code));
                }
                let body = r.body.as_ref().ok_or_else(|| "empty response".to_string())?;
                if body.len() > MAX_BODY_BYTES {
                    return Err(format!("response too large ({} bytes)", body.len()));
                }
                Ok(String::from_utf8_lossy(body).into_owned())
            });
            match body {
                Ok(body) => {
                    st.hops = 0;
                    let lines = text_feed::feed_lines(&body);
                    if lines.is_empty() {
                        log!("vjfx text: rss {url}: no items in the reply");
                        st.next_fetch = wall + RSS_RETRY_SECS;
                    } else {
                        write_cache(url, &body);
                        changed |= *st.lines != lines;
                        st.lines = Arc::new(lines);
                        st.next_fetch = wall + RSS_REFRESH_SECS;
                    }
                }
                Err(e) => {
                    log!("vjfx text: rss {url}: {e}");
                    // Start over from the document's url next time.
                    st.target = None;
                    st.hops = 0;
                    st.next_fetch = wall + RSS_RETRY_SECS;
                }
            }
        }
        changed
    }
}

/// The `Location` header of a reply (any case), trimmed; None when absent
/// or blank.
fn location(headers: &std::collections::BTreeMap<String, Vec<String>>) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("location"))
        .and_then(|(_, v)| v.first())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// A redirect's `Location` resolved against the url that answered it:
/// absolute as given, `//host/...` on the base's scheme, `/path` on the
/// base's origin, anything else next to the base's last path segment.
/// None for a base that is not an absolute url.
pub fn resolve_url(base: &str, loc: &str) -> Option<String> {
    let lower = loc.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(loc.to_string());
    }
    let scheme_end = base.find("://")?;
    let scheme = &base[..scheme_end];
    if loc.starts_with("//") {
        return Some(format!("{scheme}:{loc}"));
    }
    let after = &base[scheme_end + 3..];
    let host_end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let origin = &base[..scheme_end + 3 + host_end];
    if loc.starts_with('/') {
        return Some(format!("{origin}{loc}"));
    }
    // Relative: next to the last '/' of the base's path (its query and
    // fragment never count).
    let path = &after[host_end..];
    let path = &path[..path.find(['?', '#']).unwrap_or(path.len())];
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    Some(format!("{origin}{dir}{loc}"))
}

/// `local/vjfx` of this checkout (or `VJ_FX_ORIGIN`) — the same directory
/// the livecode loop writes its compile answers to.
#[cfg(not(target_arch = "wasm32"))]
fn vjfx_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("VJ_FX_ORIGIN") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return std::path::PathBuf::from(dir);
        }
    }
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../../local/vjfx")
}

#[cfg(not(target_arch = "wasm32"))]
fn cache_path(url: &str) -> std::path::PathBuf {
    let digest = LiveId::from_str(url).0;
    vjfx_dir().join("text").join(format!("{digest:016x}.txt"))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_cache(url: &str) -> Option<String> {
    std::fs::read_to_string(cache_path(url)).ok()
}

#[cfg(target_arch = "wasm32")]
fn read_cache(_url: &str) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn write_cache(url: &str, body: &str) {
    let path = cache_path(url);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&path, body) {
        log!("vjfx text: cache {}: {e}", path.display());
    }
}

#[cfg(target_arch = "wasm32")]
fn write_cache(_url: &str, _body: &str) {}

/// Where a relative `text_file:` path lives: the host's data root, asked
/// each time it is needed (the host may move it). A host with one (Stage's
/// VJ, Amp: the music engine's `paths::data_root`) sets it once at startup;
/// without it such a path is read as given (from the working directory).
#[cfg(not(target_arch = "wasm32"))]
static DATA_ROOT: std::sync::OnceLock<fn() -> std::path::PathBuf> = std::sync::OnceLock::new();

/// Name the host's data root for `text_file:` paths (see [`DATA_ROOT`]).
/// The first call wins.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_data_root(root: fn() -> std::path::PathBuf) {
    let _ = DATA_ROOT.set(root);
}

/// A `text_file:` path on disk: absolute as given; `resources/...` under
/// the workspace root (where the sample texts live in a checkout); anything else
/// under the host's data root ([`set_data_root`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn resolve_file_path(path: &str) -> std::path::PathBuf {
    let p = std::path::PathBuf::from(path);
    if p.is_absolute() {
        return p;
    }
    let norm = path.trim().replace('\\', "/");
    let norm = norm.trim_start_matches("./");
    if norm.starts_with("resources/") {
        // The workspace root's resources/, two levels above this library.
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(norm)
    } else {
        match DATA_ROOT.get() {
            Some(root) => root().join(p),
            None => p,
        }
    }
}

/// A bundled text fills the state once and is never re-read; true when
/// `path` names one.
fn read_bundled(path: &str, st: &mut FileState) -> bool {
    let Some(text) = bundled_text(path) else { return false };
    if !st.bundled {
        st.lines = Arc::new(text_feed::file_lines(text));
        st.bundled = true;
    }
    true
}

#[cfg(not(target_arch = "wasm32"))]
fn read_file_if_changed(path: &str, st: &mut FileState) {
    use std::io::Read;
    if read_bundled(path, st) {
        return;
    }
    let full = resolve_file_path(path);
    let meta = std::fs::metadata(&full).ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok());
    if mtime.is_some() && mtime == st.mtime {
        return;
    }
    st.mtime = mtime;
    let len = meta.map(|m| m.len()).unwrap_or(0);
    let read = std::fs::File::open(&full).and_then(|f| {
        let mut bytes = Vec::with_capacity(len.min(MAX_FILE_BYTES) as usize);
        f.take(MAX_FILE_BYTES).read_to_end(&mut bytes).map(|_| bytes)
    });
    match read {
        Ok(bytes) => {
            let mut lines = text_feed::file_lines(&String::from_utf8_lossy(&bytes));
            if len > MAX_FILE_BYTES {
                // The read stopped mid-line: that line is not the file's.
                lines.pop();
                if !st.warned {
                    st.warned = true;
                    log!(
                        "vjfx text: {}: {len} bytes, only the first {} MB are read",
                        full.display(),
                        MAX_FILE_BYTES >> 20
                    );
                }
            }
            st.lines = Arc::new(lines);
        }
        Err(_) => st.lines = Arc::default(),
    }
}

#[cfg(target_arch = "wasm32")]
fn read_file_if_changed(path: &str, st: &mut FileState) {
    read_bundled(path, st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_text_file_lives_under_the_data_root() {
        fn root() -> std::path::PathBuf {
            std::path::PathBuf::from("/data/vj")
        }
        set_data_root(root);
        let p = resolve_file_path("lines/book.txt");
        assert!(p.ends_with("lines/book.txt"));
        assert!(p.starts_with(root()));
        let abs = if cfg!(windows) { "C:/x/y.txt" } else { "/x/y.txt" };
        assert_eq!(resolve_file_path(abs), std::path::PathBuf::from(abs));
        // `resources/...` is the workspace root's folder.
        let r = resolve_file_path("resources/text/book.txt");
        assert!(r.starts_with(env!("CARGO_MANIFEST_DIR")), "{}", r.display());
        assert!(r.exists(), "the sample text ships in the checkout: {}", r.display());
    }

    #[test]
    fn a_file_channel_fills_and_follows_the_file() {
        let dir = std::env::temp_dir().join(format!("vjfx_text_sources_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("lines.txt");
        std::fs::write(&file, "one\n\n two \nthree\n").unwrap();
        let path = file.to_string_lossy().to_string();
        let req = TextRequest {
            source: "file".to_string(),
            file_path: Some(path.clone()),
            ..Default::default()
        };
        let mut st = FileState::default();
        read_file_if_changed(&path, &mut st);
        assert_eq!(*st.lines, vec!["one", "two", "three"]);
        let key = text_feed::channel_key(&req).unwrap();
        assert_eq!(key, format!("file:{path}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_big_file_is_read_up_to_the_cap_without_its_cut_line() {
        let dir = std::env::temp_dir().join(format!("vjfx_text_big_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("big.txt");
        let line = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\n";
        let n = (MAX_FILE_BYTES as usize / line.len()) + 50;
        std::fs::write(&file, line.repeat(n)).unwrap();
        let mut st = FileState::default();
        read_file_if_changed(&file.to_string_lossy(), &mut st);
        let full = line.trim_end();
        assert!(!st.lines.is_empty() && st.lines.len() < n, "{} of {n}", st.lines.len());
        assert!(st.lines.iter().all(|l| l == full), "no cut line kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_sample_texts_ship_in_the_binary() {
        let book = bundled_text("resources/text/book.txt").expect("book");
        assert!(text_feed::file_lines(book).len() >= 40);
        let glyphs = bundled_text("./resources\\text\\glyphs.txt").expect("glyphs");
        let cells: usize = text_feed::file_lines(glyphs).iter().map(|l| l.split_whitespace().count()).sum();
        assert!(cells >= 336, "a 24 x 14 field needs 336 glyphs, the sheet has {cells}");
        assert!(bundled_text("resources/text/other.txt").is_none());
        // A bundled path never touches the disk and reads once.
        let mut st = FileState::default();
        read_file_if_changed("resources/text/book.txt", &mut st);
        assert!(st.bundled && !st.lines.is_empty());
        let first = st.lines.clone();
        read_file_if_changed("resources/text/book.txt", &mut st);
        assert!(Arc::ptr_eq(&first, &st.lines));
    }

    #[test]
    fn a_redirect_location_resolves_against_the_url_that_answered() {
        let base = "https://feeds.example.org/news/top.xml?x=1";
        assert_eq!(resolve_url(base, "https://other.example/rss").as_deref(), Some("https://other.example/rss"));
        assert_eq!(resolve_url(base, "//cdn.example/f.xml").as_deref(), Some("https://cdn.example/f.xml"));
        assert_eq!(resolve_url(base, "/v2/top.xml").as_deref(), Some("https://feeds.example.org/v2/top.xml"));
        assert_eq!(resolve_url(base, "all.xml").as_deref(), Some("https://feeds.example.org/news/all.xml"));
        assert_eq!(resolve_url("https://h.example", "feed").as_deref(), Some("https://h.example/feed"));
        assert_eq!(resolve_url("not a url", "/x"), None);
        let mut headers = std::collections::BTreeMap::new();
        headers.insert("Location".to_string(), vec![" /moved ".to_string()]);
        assert_eq!(location(&headers).as_deref(), Some("/moved"));
        assert_eq!(location(&std::collections::BTreeMap::new()), None);
    }
}
