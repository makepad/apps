#![forbid(unsafe_code)]
//! The Gmail sign-in sheet: a modal over the mailbox that shows the provider's
//! sign-in page in an ephemeral web session instead of handing the address to
//! another process.
//!
//! The page runs in a `PageSession` owned by one long-lived worker thread. It
//! is made when the sheet opens, with no cookie jar shared with anything, and
//! dropped the moment the sheet closes. This is the only file of the mail app
//! that names the web runtime; mail itself is read through the static HTML
//! view, which has no scripts and no network.
//!
//! Threads. The UI thread only does non-blocking sends and `try_recv`s:
//! * UI to worker: a bounded queue. What does not fit stays in a backlog on the
//!   UI side and goes on the next frame; pointer moves in it collapse.
//! * Worker to UI: a channel plus `SignalToUI`, drained on `Event::Signal`.
//! * The session's wake (a fetch completed) enqueues a `Wake` for the worker,
//!   which then polls the session and signals the UI only if it has news.
//! * Closing flips a flag and wakes the worker, which leaves its loop and drops
//!   the session; the sheet never waits for it.
//! * What the page copies comes as news too, for the UI thread to put on the
//!   system clipboard.
use makepad_web_net::{NetError, NetLimits, NetTransport, RawHttpRequest, RawHttpResponse, WireProfile, CHROMIUM_USER_AGENT};
use makepad_web_renderer::{wt, FontCatalog, SiteTextMeasurer, WebFonts, WebResourceStore, WebSurfaceAction, WebSurfaceWidgetRefExt};
use makepad_web_runtime::{PageSession, ResourceOp, RuntimeConfig, RuntimeEvent, WakeFn};
use makepad_widgets::makepad_platform::{clipboard_read::ClipboardWrite, thread::ThreadOptions};
use makepad_widgets::*;
use std::{
    collections::VecDeque,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc,
    },
    time::{Duration, Instant},
};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.OAuthSheetBase = #(OAuthSheet::register_widget(vm))
    let secondary = #(crate::view::secondary_text_color(vm))
    let field_bg = mix(theme.color_bg_app, theme.color_text, 0.07)
    let hairline = mix(theme.color_bg_app, theme.color_text, 0.10)
    let selection = mix(theme.color_bg_app, theme.color_focus, 0.26)
    let SheetButton = ButtonFlat{
        margin: 0 padding: Inset{left: 7 right: 7 top: 3 bottom: 3} height: 26 spacing: 5
        draw_text +: {color: secondary color_hover: theme.color_text color_focus: theme.color_text text_style: theme.font_regular{font_size: 9.5}}
        draw_icon +: {color: secondary color_hover: theme.color_text}
        icon_walk: Walk{width: 14 height: 14}
        draw_bg +: {border_size: 0 border_radius: 5 color: #0000 color_hover: field_bg color_down: selection color_focus: #0000}
    }
    // The sheet is an overlay: it claims no room in the window it is placed in.
    mod.widgets.OAuthSheet = set_type_default() do mod.widgets.OAuthSheetBase{
        width: Fit height: Fit
        oauth_modal := Modal{
            content +: {
                // A small window gets a smaller sheet, never one past its edges.
                RoundedView{width: "min(800px, 100vw - 48px)" height: "min(660px, 100vh - 48px)" flow: Down draw_bg +: {color: theme.color_bg_app border_radius: 10}
                    View{width: Fill height: 44 flow: Right spacing: 4 align: Align{y: 0.5} padding: Inset{left: 10 right: 10}
                        oauth_back := SheetButton{text: "Back" draw_icon.svg: crate_resource("self:resources/icons/back.svg")}
                        oauth_reload := SheetButton{text: "Reload" draw_icon.svg: crate_resource("self:resources/icons/refresh.svg")}
                        oauth_loading := LoadingSpinner{visible: false width: 16 height: 16}
                        RoundedView{width: Fill height: 26 flow: Right spacing: 6 align: Align{y: 0.5} padding: Inset{left: 9 right: 9} draw_bg +: {color: field_bg border_radius: 13}
                            oauth_lock := View{visible: false width: Fit height: Fit
                                Icon{width: 13 height: 13 icon_walk: Walk{width: 13 height: 13} draw_icon +: {color: secondary svg: crate_resource("self:resources/icons/lock.svg")}}
                            }
                            oauth_host := Label{width: Fill height: Fit padding: 0 max_lines: 1 text_overflow: Ellipsis draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 9.5}}}
                        }
                        oauth_open := SheetButton{text: "Open in Browser"}
                        oauth_copy := SheetButton{text: "Copy link"}
                        oauth_cancel := Button{text: "Cancel" height: 26}
                    }
                    SolidView{width: Fill height: 1 draw_bg.color: hairline}
                    oauth_surface := WebSurface{width: Fill height: Fill}
                }
            }
        }
    }
}

/// What the sheet asks the mailbox around it to do. Closing is the sheet's own
/// business on `Cancel`; the others leave it open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OAuthSheetAction {
    #[default]
    None,
    /// Continue in the browser with the one-use link.
    OpenInBrowser,
    CopyLink,
    /// The Cancel button, or Escape or a press outside the sheet.
    Cancel,
}

/// Commands the UI queues for the worker before it blocks the beat: a page's
/// worth of input fits many times over.
const COMMAND_QUEUE: usize = 512;
/// Most commands one worker turn takes before it polls the page again.
const TURN_COMMANDS: usize = 64;
/// How long an idle session sleeps: its wake and its commands end it sooner.
const IDLE_BEAT: Duration = Duration::from_millis(500);
/// The beat while a navigation is under way, in case a wake is missed.
const LOADING_BEAT: Duration = Duration::from_millis(100);
/// A display frame: the page's animation frames run at most once in each.
const FRAME_BEAT: Duration = Duration::from_millis(16);
/// Room for the page's script, as a site thread of the browser has.
const WORKER_STACK: usize = 8 << 20;
/// The size the page lays out at until the surface reports its own.
const FIRST_VIEWPORT: (f32, f32) = (780.0, 600.0);

enum Msg {
    Page(wt::PageCommand),
    ScrollTo { x: f32, y: f32 },
    /// The page has something to poll: a fetch came in, or the fonts changed.
    Wake,
}

enum News {
    Frame(Box<wt::DisplayList>),
    Resource(ResourceOp),
    Cursor(wt::CursorKind),
    /// What the page put on the clipboard (a copy or a cut).
    Copy(wt::ClipboardPayload),
    /// Where the page is, for the sheet's header.
    Chrome { url: String, loading: bool, can_go_back: bool },
    Crashed,
}

/// What the header shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Header {
    badge: String,
    secure: bool,
    loading: bool,
    can_go_back: bool,
}

/// `scheme://host[:port]` of `url` and nothing after it: no user info, path,
/// query or fragment, so no `code=` or `state=` can show. A URL without an
/// authority shows its scheme alone.
pub fn redact_location(url: &str) -> String {
    let Some((scheme, rest)) = url.trim().split_once(':') else { return String::new() };
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return String::new();
    }
    let scheme = scheme.to_ascii_lowercase();
    let Some(rest) = rest.strip_prefix("//") else { return format!("{scheme}:") };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    format!("{scheme}://{}", host.to_ascii_lowercase())
}

/// The UI's end of the session: its queue, its news and the flags that end it.
struct Session {
    commands: SyncSender<Msg>,
    backlog: VecDeque<Msg>,
    news: Receiver<News>,
    closing: Arc<AtomicBool>,
    /// Set once the worker has dropped the page session.
    gone: Arc<AtomicBool>,
    catalog: Arc<FontCatalog>,
    catalog_generation: u64,
}

impl Session {
    /// Queues `msg` and sends what fits. True while something is left over.
    fn send(&mut self, msg: Msg) -> bool {
        let is_move = |msg: &Msg| matches!(msg, Msg::Page(wt::PageCommand::Input(wt::WebInputEvent::MouseMove { .. })));
        if is_move(&msg) && self.backlog.back().is_some_and(is_move) {
            self.backlog.pop_back();
        }
        self.backlog.push_back(msg);
        self.flush()
    }

    fn flush(&mut self) -> bool {
        while let Some(msg) = self.backlog.pop_front() {
            match self.commands.try_send(msg) {
                Ok(()) => {}
                Err(TrySendError::Full(msg)) => {
                    self.backlog.push_front(msg);
                    return true;
                }
                Err(TrySendError::Disconnected(_)) => self.backlog.clear(),
            }
        }
        false
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        let _ = self.commands.try_send(Msg::Wake);
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct OAuthSheet {
    #[deref]
    view: View,
    #[rust]
    session: Option<Session>,
    #[rust]
    header: Header,
    #[rust]
    retry: NextFrame,
    /// The surface takes the keyboard once it has been drawn.
    #[rust]
    focus_pending: bool,
    /// The wire the next page uses instead of the network.
    #[rust]
    transport: Option<Box<dyn NetTransport>>,
}

impl OAuthSheet {
    /// Shows the sheet and sends a new ephemeral session to `url`. An error
    /// means no sheet is shown, and the caller can use another way to sign in.
    pub fn open(&mut self, cx: &mut Cx, url: &str) -> Result<(), String> {
        self.close(cx);
        let fonts = WebFonts::new(cx);
        let catalog = FontCatalog::from_web_fonts(cx, &fonts);
        catalog.set_lookup_hook(Arc::new(|_, _, _| SignalToUI::set_ui_signal()));
        let (commands, inbox) = mpsc::sync_channel(COMMAND_QUEUE);
        let (outbox, news) = mpsc::channel();
        let closing = Arc::new(AtomicBool::new(false));
        let gone = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            transport: self.transport.take(),
            catalog: catalog.clone(),
            inbox,
            wake: commands.clone(),
            outbox,
            closing: closing.clone(),
            gone: gone.clone(),
        };
        let options = ThreadOptions { name: Some("mail-sign-in-page".into()), stack_size: Some(WORKER_STACK), ..Default::default() };
        let thread = cx.thread_spawner().spawn_worker(options, move || worker.run()).map_err(|error| error.to_string())?;
        thread.detach();
        let catalog_generation = catalog.generation();
        let mut session = Session { commands, backlog: VecDeque::new(), news, closing, gone, catalog, catalog_generation };
        if session.send(Msg::Page(wt::PageCommand::Navigate { url: url.to_owned() })) {
            self.retry = cx.new_next_frame();
        }
        self.session = Some(session);
        if let Some(mut surface) = self.view.widget(cx, ids!(oauth_surface)).as_web_surface().borrow_mut() {
            surface.clear_with_cx(cx);
        }
        self.focus_pending = true;
        self.show(cx, Header { badge: redact_location(url), secure: url.starts_with("https:"), loading: true, can_go_back: false });
        self.view.modal(cx, ids!(oauth_modal)).open(cx);
        Ok(())
    }

    /// Closes the sheet and drops its page session; the worker ends on its own.
    pub fn close(&mut self, cx: &mut Cx) {
        self.session = None;
        self.header = Header::default();
        self.focus_pending = false;
        let modal = self.view.modal(cx, ids!(oauth_modal));
        if modal.is_open() {
            modal.close(cx);
        }
    }

    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// The location the header names now.
    pub fn host_badge(&self) -> &str {
        &self.header.badge
    }

    /// Whether Back is possible now.
    pub fn can_go_back(&self) -> bool {
        self.header.can_go_back
    }

    /// Whether a navigation is under way.
    pub fn is_loading(&self) -> bool {
        self.header.loading
    }

    /// Becomes true once the page session of this sheet has been dropped.
    pub fn session_probe(&self) -> Option<Arc<AtomicBool>> {
        self.session.as_ref().map(|session| session.gone.clone())
    }

    /// Makes the next page use `transport` rather than the network.
    pub fn arm_transport(&mut self, transport: Box<dyn NetTransport>) {
        self.transport = Some(transport);
    }

    /// Hands `command` to the open session.
    pub fn command(&mut self, cx: &mut Cx, command: wt::PageCommand) {
        self.send(cx, Msg::Page(command));
    }

    fn send(&mut self, cx: &mut Cx, msg: Msg) {
        if self.session.as_mut().is_some_and(|session| session.send(msg)) {
            self.retry = cx.new_next_frame();
        }
    }

    /// Takes the page's news. Cheap when there is none.
    pub fn poll(&mut self, cx: &mut Cx) {
        let Some(session) = &mut self.session else { return };
        let mut news = Vec::new();
        let mut lost = false;
        loop {
            match session.news.try_recv() {
                Ok(item) => news.push(item),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    lost = true;
                    break;
                }
            }
        }
        if news.is_empty() && !lost {
            return;
        }
        let surface = self.view.widget(cx, ids!(oauth_surface)).as_web_surface();
        let mut header = self.header.clone();
        for item in news {
            match item {
                News::Resource(op) => {
                    if let Some(Err(error)) = surface.with_resources(cx, |cx, store| apply_resource(cx, store, op)) {
                        log!("mail: a sign-in page resource was refused: {error}");
                    }
                }
                News::Frame(list) => surface.set_display_list(cx, Rc::new(*list)),
                News::Cursor(cursor) => surface.set_cursor(cursor),
                News::Copy(payload) => {
                    cx.copy_to_clipboard_flavours(ClipboardWrite { text: payload.text.unwrap_or_default(), html: payload.html, markdown: None });
                }
                News::Chrome { url, loading, can_go_back } => {
                    header = Header { badge: redact_location(&url), secure: url.starts_with("https:"), loading, can_go_back };
                }
                News::Crashed => {
                    log!("mail: the sign-in page stopped");
                    header.loading = false;
                }
            }
        }
        if lost {
            header.loading = false;
        }
        self.show(cx, header);
    }

    fn show(&mut self, cx: &mut Cx, header: Header) {
        if header == self.header {
            return;
        }
        self.view.label(cx, ids!(oauth_host)).set_text(cx, &header.badge);
        self.view.widget(cx, ids!(oauth_lock)).set_visible(cx, header.secure);
        self.view.widget(cx, ids!(oauth_loading)).set_visible(cx, header.loading);
        self.view.button(cx, ids!(oauth_back)).set_enabled(cx, header.can_go_back);
        self.header = header;
        self.view.redraw(cx);
    }

    /// Lets the worker see fonts the system has supplied since.
    fn sync_fonts(&mut self, cx: &mut Cx) {
        let Some(session) = &mut self.session else { return };
        session.catalog.sync_from_cx(cx);
        let generation = session.catalog.generation();
        if generation != session.catalog_generation {
            session.catalog_generation = generation;
            self.send(cx, Msg::Wake);
        }
    }

    fn input(&mut self, cx: &mut Cx, input: wt::WebInputEvent) {
        if self.focus_pending && matches!(input, wt::WebInputEvent::Resize { .. }) {
            self.focus_pending = false;
            self.view.widget(cx, ids!(oauth_surface)).set_key_focus(cx);
        }
        self.send(cx, Msg::Page(wt::PageCommand::Input(input)));
    }

    fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let uid = self.widget_uid();
        let modal = self.view.modal(cx, ids!(oauth_modal));
        if self.session.is_none() {
            return;
        }
        let surface = self.view.widget(cx, ids!(oauth_surface)).as_web_surface();
        for action in actions.filter_widget_actions(surface.widget_uid()) {
            match action.cast::<WebSurfaceAction>() {
                WebSurfaceAction::Input(input) => self.input(cx, input),
                WebSurfaceAction::ScrollTo { x, y } => self.send(cx, Msg::ScrollTo { x, y }),
                _ => {}
            }
        }
        if self.view.button(cx, ids!(oauth_back)).clicked(actions) {
            self.send(cx, Msg::Page(wt::PageCommand::Back));
        }
        if self.view.button(cx, ids!(oauth_reload)).clicked(actions) {
            self.send(cx, Msg::Page(wt::PageCommand::Reload));
        }
        if self.view.button(cx, ids!(oauth_open)).clicked(actions) {
            cx.widget_action(uid, OAuthSheetAction::OpenInBrowser);
        }
        if self.view.button(cx, ids!(oauth_copy)).clicked(actions) {
            cx.widget_action(uid, OAuthSheetAction::CopyLink);
        }
        if self.view.button(cx, ids!(oauth_cancel)).clicked(actions) || modal.dismissed(actions) {
            self.close(cx);
            cx.widget_action(uid, OAuthSheetAction::Cancel);
        }
    }
}

impl Widget for OAuthSheet {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if self.retry.is_event(event).is_some() {
            if self.session.as_mut().is_some_and(|session| session.flush()) {
                self.retry = cx.new_next_frame();
            }
        }
        match event {
            Event::Signal => {
                self.poll(cx);
                self.sync_fonts(cx);
            }
            Event::Actions(actions) => self.actions(cx, actions),
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

impl OAuthSheetRef {
    pub fn open(&self, cx: &mut Cx, url: &str) -> Result<(), String> {
        match self.borrow_mut() {
            Some(mut inner) => inner.open(cx, url),
            None => Err("The sign-in sheet is not part of this window.".into()),
        }
    }

    pub fn close(&self, cx: &mut Cx) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.close(cx);
        }
    }

    pub fn is_open(&self) -> bool {
        self.borrow().is_some_and(|inner| inner.is_open())
    }

    pub fn poll(&self, cx: &mut Cx) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.poll(cx);
        }
    }

    /// What the sheet asks for among `actions`, in order.
    pub fn actions(&self, actions: &Actions) -> Vec<OAuthSheetAction> {
        actions.filter_widget_actions(self.widget_uid()).map(|action| action.cast::<OAuthSheetAction>())
            .filter(|action| *action != OAuthSheetAction::None).collect()
    }

    pub fn host_badge(&self) -> String {
        self.borrow().map(|inner| inner.host_badge().to_owned()).unwrap_or_default()
    }

    pub fn can_go_back(&self) -> bool {
        self.borrow().is_some_and(|inner| inner.can_go_back())
    }

    pub fn is_loading(&self) -> bool {
        self.borrow().is_some_and(|inner| inner.is_loading())
    }

    pub fn session_probe(&self) -> Option<Arc<AtomicBool>> {
        self.borrow().and_then(|inner| inner.session_probe())
    }

    pub fn arm_transport(&self, transport: Box<dyn NetTransport>) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.arm_transport(transport);
        }
    }

    pub fn command(&self, cx: &mut Cx, command: wt::PageCommand) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.command(cx, command);
        }
    }
}

/// A wire handed in by the host, in place of the network.
struct Injected(Box<dyn NetTransport>);

impl NetTransport for Injected {
    fn round_trip(&self, req: &RawHttpRequest, limits: &NetLimits) -> Result<RawHttpResponse, NetError> {
        self.0.round_trip(req, limits)
    }
}

/// The page's clipboard: what it copies goes to the system clipboard through the
/// sheet. It reads none; a paste brings its text along.
struct SheetClipboard(mpsc::Sender<News>);

impl wt::ClipboardHost for SheetClipboard {
    fn write(&self, _origin: &str, payload: wt::ClipboardPayload) -> Result<(), String> {
        self.0.send(News::Copy(payload)).map_err(|_| "The sign-in sheet has closed.".to_string())?;
        SignalToUI::set_ui_signal();
        Ok(())
    }

    fn request_read(&self, _origin: &str, _request_id: u64) -> Result<(), String> {
        Err("The sign-in sheet reads no clipboard.".into())
    }

    fn poll_read(&self, _request_id: u64) -> Option<Result<wt::ClipboardPayload, String>> {
        None
    }
}

/// The page's settings: a window as the browser's pages have, with cookies of its
/// own and the sheet's clipboard.
fn page_config(wake: WakeFn, clipboard: SheetClipboard) -> RuntimeConfig {
    RuntimeConfig {
        enable_js: true,
        wire_profile: WireProfile::ChromiumMacOs,
        user_agent: CHROMIUM_USER_AGENT.to_owned(),
        allow_local_network: true,
        allow_file_urls: false,
        fetch_favicons: false,
        web_gpu_policy: wt::WebGpuPolicy::Disabled,
        shared_cookies: None,
        clipboard_host: Some(Arc::new(clipboard)),
        wake: Some(wake),
        ..Default::default()
    }
}

/// The page session, on the computer's time zone as the browser's pages are.
fn open_page(config: RuntimeConfig, transport: Option<Box<dyn NetTransport>>, timezone: Option<String>) -> PageSession {
    let size = wt::Size::new(FIRST_VIEWPORT.0, FIRST_VIEWPORT.1);
    let mut session = match transport {
        Some(transport) => PageSession::with_transport(size, config, Injected(transport)),
        None => PageSession::new(size, config),
    };
    session.set_timezone(timezone);
    session
}

/// When the page's animation frames run: at most once a display frame, however
/// much input comes in between, as a browser runs them when it updates the screen.
#[derive(Default)]
struct FramePace {
    last: Option<Instant>,
}

impl FramePace {
    /// How long until the next frame may run.
    fn wait(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |last| (last + FRAME_BEAT).saturating_duration_since(now))
    }

    /// Whether a frame runs now: one is wanted and its beat has come.
    fn take(&mut self, wanted: bool, now: Instant) -> bool {
        let due = wanted && self.wait(now).is_zero();
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// A turn's messages with each run of pointer moves, and of scroll targets, cut to
/// its last: a page slower than the pointer catches up with it instead of replaying
/// every step. Wakes only end the wait, so they go.
fn coalesce(turn: Vec<Msg>) -> Vec<Msg> {
    let is_move = |msg: &Msg| matches!(msg, Msg::Page(wt::PageCommand::Input(wt::WebInputEvent::MouseMove { .. })));
    let mut kept: Vec<Msg> = Vec::with_capacity(turn.len());
    for msg in turn.into_iter().filter(|msg| !matches!(msg, Msg::Wake)) {
        let superseded = match kept.last() {
            Some(last) => (is_move(last) && is_move(&msg)) || matches!((last, &msg), (Msg::ScrollTo { .. }, Msg::ScrollTo { .. })),
            None => false,
        };
        if superseded {
            kept.pop();
        }
        kept.push(msg);
    }
    kept
}

/// Sets `gone` when it is dropped, which is after the page session it outlives.
struct Gone(Arc<AtomicBool>);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// What the worker thread owns: the page session is made on it and stays on it.
struct Worker {
    transport: Option<Box<dyn NetTransport>>,
    catalog: Arc<FontCatalog>,
    inbox: Receiver<Msg>,
    wake: SyncSender<Msg>,
    outbox: mpsc::Sender<News>,
    closing: Arc<AtomicBool>,
    gone: Arc<AtomicBool>,
}

impl Worker {
    fn run(self) {
        let Worker { transport, catalog, inbox, wake, outbox, closing, gone } = self;
        let _gone = Gone(gone);
        // A full queue already holds work that ends in a poll, so a lost wake costs nothing.
        let wake: WakeFn = Arc::new(move || {
            let _ = wake.try_send(Msg::Wake);
        });
        let config = page_config(wake, SheetClipboard(outbox.clone()));
        let mut session = open_page(config, transport, PageSession::detect_host_timezone());
        let mut measurer = SiteTextMeasurer::new(catalog);
        let mut told = None;
        let mut pace = FramePace::default();
        while !closing.load(Ordering::Acquire) {
            let beat = if session.has_pending_raf() { pace.wait(Instant::now()) } else { session.next_wakeup().unwrap_or(IDLE_BEAT) };
            let beat = beat.clamp(Duration::from_millis(1), if session.is_loading() { LOADING_BEAT } else { IDLE_BEAT });
            let mut turn = Vec::new();
            match inbox.recv_timeout(beat) {
                Ok(msg) => turn.push(msg),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            turn.extend(inbox.try_iter().take(TURN_COMMANDS));
            if closing.load(Ordering::Acquire) {
                break;
            }
            let mut events = Vec::new();
            for msg in coalesce(turn) {
                match msg {
                    Msg::Page(command) => events.extend(session.handle_command(command, &mut measurer)),
                    Msg::ScrollTo { x, y } => events.extend(session.scroll_viewport_to(x, y, &mut measurer)),
                    Msg::Wake => {}
                }
            }
            if measurer.sync_generation() {
                session.invalidate_fonts();
            }
            let raf = pace.take(session.has_pending_raf(), Instant::now());
            events.extend(session.tick(raf, &mut measurer));
            let mut news = news_of(events, &mut measurer, &mut session);
            let chrome = (session.url().to_owned(), session.is_loading(), session.can_go_back());
            if told.as_ref() != Some(&chrome) {
                told = Some(chrome.clone());
                news.push(News::Chrome { url: chrome.0, loading: chrome.1, can_go_back: chrome.2 });
            }
            if news.is_empty() {
                continue;
            }
            for item in news {
                if outbox.send(item).is_err() {
                    return;
                }
            }
            SignalToUI::set_ui_signal();
        }
    }
}

/// What of a turn's events the sheet shows: resources in order, then the last
/// frame and cursor. Fonts the page loaded are also the worker's own to measure with.
fn news_of(events: Vec<RuntimeEvent>, measurer: &mut SiteTextMeasurer, session: &mut PageSession) -> Vec<News> {
    let mut news = Vec::new();
    let (mut frame, mut cursor, mut fonts_changed) = (None, None, false);
    for event in events {
        match event {
            RuntimeEvent::Page(wt::PageEvent::Frame(list)) => frame = Some(list),
            RuntimeEvent::Page(wt::PageEvent::CursorChanged(kind)) => cursor = Some(kind),
            RuntimeEvent::Page(wt::PageEvent::Crashed(_)) => news.push(News::Crashed),
            RuntimeEvent::Resource(op) => {
                match &op {
                    ResourceOp::Clear => {
                        measurer.clear_web_fonts();
                        fonts_changed = true;
                    }
                    ResourceOp::PutFont { family, weight_min, weight_max, italic, sfnt_bytes, .. } => {
                        let bytes = measurer.intern_web_font_bytes(sfnt_bytes);
                        measurer.put_web_font_with_range(family.clone(), *weight_min, *weight_max, *italic, bytes);
                        fonts_changed = true;
                    }
                    _ => {}
                }
                news.push(News::Resource(op));
            }
            _ => {}
        }
    }
    if fonts_changed {
        session.invalidate_fonts();
    }
    news.extend(frame.map(|list| News::Frame(Box::new(list))));
    news.extend(cursor.map(News::Cursor));
    news
}

/// Puts what a resource op carries into the surface's store.
fn apply_resource(cx: &mut Cx, store: &mut WebResourceStore, op: ResourceOp) -> Result<(), String> {
    match op {
        ResourceOp::Clear => {
            store.clear_with_cx(cx);
            Ok(())
        }
        ResourceOp::PutFont { handle, family, weight_min, weight_max, italic, unicode_ranges, sfnt_bytes } => {
            store.put_font(cx, handle.0, &family, weight_min, weight_max, italic, unicode_ranges, &sfnt_bytes)
        }
        ResourceOp::RemoveFont { handle } => {
            store.remove_font(cx, handle.0);
            Ok(())
        }
        ResourceOp::SetFontOrder { handles } => {
            store.set_font_order(&handles.into_iter().map(|handle| handle.0).collect::<Vec<_>>());
            Ok(())
        }
        ResourceOp::PutImageRgba { handle, width, height, rgba } => store.put_image_rgba(cx, handle, width, height, &rgba),
        ResourceOp::PutImageEncoded { handle, width, height, rgba: Some(pixels), encoded, max_dim } => {
            store.put_image_rgba_with_encoded(cx, handle, width, height, &pixels, &encoded, max_dim)
        }
        ResourceOp::PutImageEncoded { handle, rgba: None, encoded, max_dim, .. } => {
            store.put_encoded_image_bounded(cx, handle, &encoded, max_dim).map(|_| ())
        }
        ResourceOp::RemoveImage { handle } => {
            store.remove_image(handle);
            Ok(())
        }
        ResourceOp::PutCanvasRgba { handle, width, height, rgba } => {
            store.put_rgba(cx, handle, width, height, &rgba);
            Ok(())
        }
        ResourceOp::PutCanvasGpu { handle, surface } => {
            store.put_canvas_gpu(cx, handle, surface);
            Ok(())
        }
        ResourceOp::RemoveCanvas { handle } => {
            store.remove_canvas(handle);
            Ok(())
        }
        ResourceOp::PutSvg { handle, source } => store.put_svg(handle, &source).map(|_| ()),
        ResourceOp::RemoveSvg { handle } => {
            store.remove_svg(handle);
            Ok(())
        }
        ResourceOp::PutVideoFrame { handle, frame, .. } => {
            store.put_video_frame(cx, handle, frame);
            Ok(())
        }
        ResourceOp::RemoveVideo { handle } => {
            store.remove_video(handle);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{coalesce, open_page, page_config, redact_location, FramePace, Msg, News, SheetClipboard, FRAME_BEAT};
    use makepad_web_net::MockTransport;
    use makepad_web_renderer::wt;
    use makepad_web_runtime::{PageSession, RuntimeEvent};
    use std::{
        sync::{mpsc, Arc},
        time::{Duration, Instant},
    };

    fn eval(page: &mut PageSession, source: &str) -> String {
        let events = page.handle_command(wt::PageCommand::EvalJs { id: 1, source: source.into() }, &mut wt::FixedTextMeasurer);
        events.into_iter().find_map(|event| match event {
            RuntimeEvent::Page(wt::PageEvent::EvalResult { ok: true, value, .. }) => Some(value),
            RuntimeEvent::Page(wt::PageEvent::EvalResult { value, .. }) => panic!("{source} threw {value}"),
            _ => None,
        }).expect("an eval result")
    }

    /// The sign-in page is a window as the browser's are, on the computer's clock,
    /// and what it copies or cuts reaches the sheet for the system clipboard.
    #[test]
    fn the_page_is_a_window_on_the_computers_clock_and_copies_through_the_sheet() {
        let (outbox, news) = mpsc::channel();
        let config = page_config(Arc::new(|| {}), SheetClipboard(outbox));
        let mut page = open_page(config, Some(Box::new(MockTransport::default())), Some("Asia/Tokyo".into()));
        let html = "<input id=e value=sample@example.test>".to_string();
        page.handle_command(wt::PageCommand::LoadHtml { base_url: "https://identity.example.test/".into(), html }, &mut wt::FixedTextMeasurer);
        let window = "['serviceWorker' in navigator, Intl.DateTimeFormat().resolvedOptions().timeZone, new Date(0).getTimezoneOffset()].join()";
        assert_eq!(eval(&mut page, window), "true,Asia/Tokyo,-540");
        eval(&mut page, "e.focus(); e.select()");
        for input in [wt::WebInputEvent::Copy, wt::WebInputEvent::Cut] {
            page.handle_command(wt::PageCommand::Input(input), &mut wt::FixedTextMeasurer);
        }
        let copied: Vec<_> = news.try_iter().filter_map(|news| match news {
            News::Copy(payload) => payload.text,
            _ => None,
        }).collect();
        assert_eq!(copied, ["sample@example.test", "sample@example.test"]);
        assert_eq!(eval(&mut page, "e.value"), "", "the cut text left the field once it was on the clipboard");
    }

    #[test]
    fn animation_frames_run_once_a_display_frame_however_much_input_comes() {
        let mut pace = FramePace::default();
        let start = Instant::now();
        assert!(!pace.take(false, start), "no frame unless the page wants one");
        assert!(pace.take(true, start));
        for ms in [1, 5, 15] {
            assert!(!pace.take(true, start + Duration::from_millis(ms)), "input {ms} ms later runs no frame");
        }
        assert_eq!(pace.wait(start + Duration::from_millis(10)), FRAME_BEAT - Duration::from_millis(10));
        assert!(pace.take(true, start + FRAME_BEAT));
    }

    #[test]
    fn a_turn_keeps_the_last_of_each_run_of_moves_and_all_other_input() {
        let input = |event| Msg::Page(wt::PageCommand::Input(event));
        let moved = |x| input(wt::WebInputEvent::MouseMove { x, y: 0.0 });
        let turn = vec![
            moved(1.0), moved(2.0), Msg::Wake, moved(3.0),
            input(wt::WebInputEvent::MouseDown { x: 3.0, y: 0.0, button: 0, clicks: 1 }),
            moved(4.0), moved(5.0),
            Msg::ScrollTo { x: 0.0, y: 10.0 }, Msg::ScrollTo { x: 0.0, y: 20.0 },
            input(wt::WebInputEvent::TextInput { text: "a".into() }),
        ];
        let kept: Vec<String> = coalesce(turn).iter().map(|msg| match msg {
            Msg::Page(wt::PageCommand::Input(wt::WebInputEvent::MouseMove { x, .. })) => format!("move {x}"),
            Msg::Page(wt::PageCommand::Input(wt::WebInputEvent::MouseDown { .. })) => "down".into(),
            Msg::Page(wt::PageCommand::Input(wt::WebInputEvent::TextInput { text })) => format!("text {text}"),
            Msg::ScrollTo { y, .. } => format!("scroll {y}"),
            _ => "other".into(),
        }).collect();
        assert_eq!(kept, ["move 3", "down", "move 5", "scroll 20", "text a"]);
    }

    /// Only this file may name the web runtime: mail is read through the static HTML view.
    #[test]
    fn only_the_sign_in_sheet_names_the_web_runtime() {
        fn visit(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") && !path.ends_with("oauth_sheet.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let code = text.split("#[cfg(test)]").next().unwrap();
                    for word in ["makepad_web_runtime", "PageSession"] {
                        if code.contains(word) {
                            found.push(format!("{} names {word}", path.display()));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        visit(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn the_badge_names_the_origin_and_nothing_after_it() {
        for (url, shown) in [
            ("https://accounts.google.com/o/oauth2/v2/auth?client_id=x&state=s&code_challenge=c", "https://accounts.google.com"),
            ("HTTPS://Accounts.Google.com:8443/x#code=1", "https://accounts.google.com:8443"),
            ("http://127.0.0.1:49152/callback?code=a%2Bb&state=s", "http://127.0.0.1:49152"),
            ("https://user:secret@host.test?code=1", "https://host.test"),
            ("https://host.test\\path?code=1", "https://host.test"),
            ("about:blank", "about:"),
            ("data:text/html,<p>code=1</p>", "data:"),
            ("not a url", ""),
            ("", ""),
        ] {
            let badge = redact_location(url);
            assert_eq!(badge, shown, "{url}");
            assert!(!badge.contains(['?', '#', '=']) && !badge.contains("code") && !badge.contains("state"), "{badge}");
        }
    }
}
