//! Fab's local snapshot/1 service.
use makepad_git::{config, Repository};
use makepad_remote::{program::{ServiceClose, ServiceData, ServiceOpen, ServiceSink}, snapshot::{self, GitRef}};
use makepad_widgets::{Cx, SignalToUI, makepad_platform::thread::{Class, TaskPool}};
use std::{collections::{BTreeMap, VecDeque}, ffi::c_void, path::Path, sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}}};

const MEDIA: &str = "application/x-makepad-plate";
const PEER_REFUSAL: &str = "This Fab doesn't open plates from other people yet.";
pub(super) const CALLBACKS: (ServiceOpen, ServiceClose, ServiceData) = (open, close, data);

pub(super) fn register(cx: &Cx) {
    #[cfg(not(target_arch = "wasm32"))]
    match cx.task_pool().submit_named(Class::Background, "Fab snapshot service", || {
        let (open, close, data) = CALLBACKS;
        makepad_widgets::makepad_platform::remote::register_service("snapshot", 1, open, close, Some(data));
    }) {
        Ok(job) => job.detach(),
        Err(e) => makepad_widgets::log!("fab: registering the snapshot service: {e}"),
    }
}

struct Channel {
    sink: ServiceSink,
    // The endpoint owns this context until its last sink call, on whichever thread ends it.
    ctx: usize,
    wants_data: bool,
}

impl Channel {
    fn send(&self, kind: u32, bytes: &[u8]) {
        (self.sink)(self.ctx as *mut c_void, kind, bytes.as_ptr(), bytes.len());
    }

    fn answer(self, result: Result<&[u8], &str>) {
        match result {
            Ok(bytes) => { self.send(0, bytes); self.send(1, &[]); }
            Err(reason) => self.send(2, reason.as_bytes()),
        }
    }
}

static CHANNELS: Mutex<BTreeMap<usize, Channel>> = Mutex::new(BTreeMap::new());
static REQUESTS: Mutex<VecDeque<Request>> = Mutex::new(VecDeque::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);

/// Only the thread that removes the channel uses its sink. Closing a pending request,
/// finishing a worker job, and dropping an unrun job can race without a second end call.
pub(super) struct Reply(usize);

impl Reply {
    fn finish(&self, result: Result<&[u8], &str>) {
        let channel = CHANNELS.lock().unwrap().remove(&self.0);
        if let Some(channel) = channel { channel.answer(result); }
    }

    pub(super) fn pending(&self) -> bool { CHANNELS.lock().unwrap().contains_key(&self.0) }

    pub(super) fn opened(self, result: Result<&str, &str>) {
        let json = result.map(|name| makepad_strict_json::obj(vec![("opened", makepad_strict_json::s(name))]).to_json());
        self.finish(json.as_ref().map(|j| j.as_bytes()).map_err(|e| *e));
    }

    pub(super) fn get(self, session: Option<&fab_ai::Session>, pool: &TaskPool) {
        if !self.pending() { return; }
        let capture = session.ok_or_else(|| "Fab has no plate open".to_string()).and_then(|s| {
            Ok((s.snapshot()?, s.model.name.clone(), git_ref(s.path.as_deref())))
        });
        let (entries, name, git) = match capture {
            Ok(capture) => capture,
            Err(e) => { self.finish(Err(&e)); return; }
        };
        match pool.submit_named(Class::Interactive, "Fab pack snapshot", move || {
            if !self.pending() { return; }
            let record = entries.pack().map(|bytes| snapshot::encode(&snapshot::Snapshot { media: MEDIA.into(), name, git, bytes }));
            self.finish(record.as_deref().map_err(String::as_str));
        }) {
            Ok(job) => job.detach(),
            Err(e) => makepad_widgets::log!("fab: queueing snapshot pack: {e}"),
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) { self.finish(Err("Fab could not finish the snapshot request")); }
}

pub(super) enum Request { Get(Reply), Open(Reply, Arc<[u8]>) }

fn queue(request: Request) {
    REQUESTS.lock().unwrap().push_back(request);
    SignalToUI::set_ui_signal();
}

pub(super) fn take_requests() -> VecDeque<Request> {
    std::mem::take(&mut *REQUESTS.lock().unwrap())
}

enum Op { Caps, Get, Open }

fn parse(args: &[u8]) -> Result<Op, &'static str> {
    let (mut op, mut media, mut origin) = (None, None, None);
    for arg in std::str::from_utf8(args).map_err(|_| "invalid snapshot arguments")?.split_ascii_whitespace() {
        let (key, value) = arg.split_once('=').ok_or("invalid snapshot argument")?;
        let field = match key { "op" => &mut op, "media" => &mut media, "origin" => &mut origin, _ => return Err("unknown snapshot argument") };
        if field.replace(value).is_some() { return Err("duplicate snapshot argument"); }
    }
    match (op, media, origin) {
        (Some("caps"), None, None) => Ok(Op::Caps),
        (Some("get"), None, None) => Ok(Op::Get),
        (Some("open"), _, Some("peer")) => Err(PEER_REFUSAL),
        (Some("open"), Some(MEDIA), Some("mine")) => Ok(Op::Open),
        (Some("open"), Some(MEDIA), _) => Err("invalid snapshot origin"),
        (Some("open"), _, _) => Err("Fab opens only plate snapshots"),
        _ => Err("unknown snapshot operation or arguments"),
    }
}

extern "C" fn open(ptr: *const u8, len: usize, sink: ServiceSink, ctx: *mut c_void) -> usize {
    let mut channel = Channel { ctx: ctx as usize, sink, wants_data: false };
    let args = if ptr.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
    let op = match parse(args) {
        Ok(op) => op,
        Err(reason) => { channel.answer(Err(reason)); return 0; }
    };
    let Ok(id) = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1)) else {
        channel.answer(Err("snapshot handles exhausted"));
        return 0;
    };
    if matches!(op, Op::Caps) {
        channel.answer(Ok(br#"{"opens":[{"media":"application/x-makepad-plate","peer":false}]}"#));
    } else {
        channel.wants_data = matches!(op, Op::Open);
        CHANNELS.lock().unwrap().insert(id, channel);
        if matches!(op, Op::Get) { queue(Request::Get(Reply(id))); }
    }
    id
}

extern "C" fn data(id: usize, ptr: *const u8, len: usize) -> bool {
    let mut channels = CHANNELS.lock().unwrap();
    let Some(channel) = channels.get_mut(&id) else { return true };
    if !std::mem::take(&mut channel.wants_data) {
        let channel = channels.remove(&id).unwrap();
        drop(channels);
        channel.answer(Err("unexpected snapshot DATA"));
        return true;
    }
    drop(channels);
    let bytes = if ptr.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
    queue(Request::Open(Reply(id), Arc::from(bytes)));
    true
}

extern "C" fn close(id: usize) {
    let channel = CHANNELS.lock().unwrap().remove(&id);
    if let Some(channel) = channel { channel.send(1, &[]); }
}

fn git_ref(file: Option<&Path>) -> Option<GitRef> {
    let file = file?.canonicalize().ok()?;
    if !file.is_file() { return None; }
    let repo = Repository::open(file.parent()?).ok()?;
    let settings = config::read_file(&repo.common_dir.join("config")).ok()?;
    let url = config::get(&settings, "remote.origin.url").ok()??;
    // Git also accepts local paths and file: URLs as remotes. Only a network address is shareable.
    let host = if let Some((scheme, rest)) = url.split_once("://") {
        if scheme.eq_ignore_ascii_case("file") || !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            || !scheme.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c)) { return None; }
        rest.split(['/', '?', '#']).next()?
    } else {
        let (host, path) = url.split_once(':')?;
        if host.eq_ignore_ascii_case("file") || host.len() == 1 || host.contains('/') || path.is_empty()
            || url.split(['/', '?', '#']).next()?.contains('@') { return None; }
        host
    };
    if host.is_empty() || host.contains('@') || url.contains('\\') || url.len() > 1024 || url.chars().any(char::is_control) {
        return None;
    }
    let path = file.strip_prefix(&repo.workdir).ok()?.to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
    let drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && path.as_bytes().get(1) == Some(&b':');
    if path.is_empty() || drive || path.len() > 1024 || path.contains('\\') || path.chars().any(char::is_control) { return None; }
    Some(GitRef { repo: url, commit: repo.head_oid().ok()?.to_hex(), path })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_git_ref_needs_a_remote_and_never_carries_userinfo() {
        assert!(git_ref(None).is_none());
        let root = std::env::temp_dir().join(format!("fab-shot-git-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let git = root.join(".git");
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let mut repo = Repository::open(&root).unwrap();
        let relative = "plates/fold.fab.splash";
        let file = root.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"plate").unwrap();
        repo.stage_file(relative).unwrap();
        let oid = repo.commit("plate", makepad_git::Signature {
            name: "Test".into(), email: "test@example.org".into(), timestamp: 0, tz_offset: "+0000".into(),
        }).unwrap();
        assert!(git_ref(Some(&file)).is_none(), "a commit alone has no shareable address");
        let cfg = git.join("config");
        let url = "https://example.org/plates.git";
        config::set_in_file(&cfg, "remote.origin.url", url).unwrap();
        assert_eq!(git_ref(Some(&file)), Some(GitRef { repo: url.into(), commit: oid.to_hex(), path: relative.into() }));
        for url in ["https://account@example.org/plates.git", "ssh://account:password@example.org/plates",
                    "account@example.org:plates", "file:///plates", root.to_str().unwrap()] {
            config::set_in_file(&cfg, "remote.origin.url", url).unwrap();
            assert!(git_ref(Some(&file)).is_none(), "private remote produced a git ref");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
