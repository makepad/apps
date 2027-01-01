//! The way to the Duck app: the page's bridge in a browser. Natively a WebSocket (`--ws`), or a duck
//! made up here.
use makepad_duck_remote_proto::Command;
#[cfg(not(target_arch = "wasm32"))]
use makepad_duck_remote_proto::SOCKET;
#[cfg(not(target_arch = "wasm32"))]
use makepad_widgets::makepad_network::{WebSocketTransport, WsMessage, WsSend};
use makepad_widgets::*;

/// The channels of `makepad-wasm-remote`: whether the link is up, which only the page tells, what matters
/// only now, and lines.
#[cfg(target_arch = "wasm32")]
const LINK: u8 = 0;
pub const LIVE: u8 = 1;
pub const LINES: u8 = 2;

/// What came in.
pub enum Incoming<'a> {
    Up(bool),
    Message(u8, &'a [u8]),
    #[cfg(not(target_arch = "wasm32"))]
    Demo(&'a mut crate::demo::Demo),
}

#[cfg(target_arch = "wasm32")]
#[derive(Default)]
pub struct Link;

#[cfg(target_arch = "wasm32")]
impl Link {
    pub fn start(&mut self, _cx: &mut Cx) {}

    pub fn send(&mut self, cx: &mut Cx, command: &Command) { cx.send_web_host_bytes(LINES as u32, command.line().into_bytes()); }

    pub fn handle(&mut self, cx: &mut Cx, event: &Event, mut take: impl FnMut(&mut Cx, Incoming)) {
        let Event::WebHostBytes(message) = event else { return };
        match message.channel as u8 {
            LINK => take(cx, Incoming::Up(message.bytes == [1])),
            channel => take(cx, Incoming::Message(channel, &message.bytes)),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub enum Link {
    #[default]
    Off,
    Demo(Box<crate::demo::Demo>, Timer),
    Socket { url: String, id: LiveId, tries: u64, retry: Timer },
}

/// How long until the socket is tried again, in seconds.
#[cfg(not(target_arch = "wasm32"))]
const RETRY: f64 = 1.0;

/// The socket of a page's address, or the address itself if it names one: `ws://host:8088` is enough.
#[cfg(not(target_arch = "wasm32"))]
fn socket_url(given: &str) -> String {
    let rest = given.split_once("://").map_or(given, |(_, rest)| rest);
    let secure = given.starts_with("https://") || given.starts_with("wss://");
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = if path.is_empty() { format!("ws/{SOCKET}") } else { path.into() };
    format!("{}://{host}/{path}", if secure { "wss" } else { "ws" })
}

#[cfg(not(target_arch = "wasm32"))]
impl Link {
    pub fn start(&mut self, cx: &mut Cx) {
        let args: Vec<String> = std::env::args().collect();
        let given = args.iter().enumerate().find_map(|(i, arg)| if arg == "--ws" { args.get(i + 1).cloned() } else { arg.strip_prefix("--ws=").map(String::from) });
        *self = match given {
            Some(url) => Self::Socket { url: socket_url(&url), id: LiveId(0), tries: 0, retry: Timer::empty() },
            None => Self::Demo(Box::default(), cx.start_interval(1. / crate::demo::RATE)),
        };
        self.open(cx);
    }

    fn open(&mut self, cx: &mut Cx) {
        let Self::Socket { url, id, tries, retry } = self else { return };
        *tries += 1;
        *id = live_id_num!(duck_remote, *tries);
        let mut request = HttpRequest::new(url.clone(), HttpMethod::GET);
        request.set_websocket_transport(WebSocketTransport::PlainTcp);
        if let Err(why) = cx.net.ws_open(*id, request) {
            log!("{url}: {why:?}");
            *retry = cx.start_timeout(RETRY);
        }
    }

    pub fn send(&mut self, cx: &mut Cx, command: &Command) {
        match self {
            Self::Off => {}
            Self::Demo(demo, _) => demo.take(command),
            // A socket that is down loses it, as the page's bridge does.
            Self::Socket { id, .. } => { let _ = cx.net.ws_send(*id, WsSend::Text(command.line())); }
        }
    }

    pub fn handle(&mut self, cx: &mut Cx, event: &Event, mut take: impl FnMut(&mut Cx, Incoming)) {
        match self {
            Self::Off => {}
            Self::Demo(demo, timer) => {
                if timer.is_event(event).is_some() { take(cx, Incoming::Demo(demo)); }
            }
            Self::Socket { id, retry, .. } => {
                let mut is_lost = retry.is_event(event).is_some();
                let Event::NetworkResponses(responses) = event else {
                    if is_lost { self.open(cx); }
                    return;
                };
                for response in responses {
                    match response {
                        NetworkResponse::WsOpened { socket_id } if socket_id == id => take(cx, Incoming::Up(true)),
                        NetworkResponse::WsMessage { socket_id, message: WsMessage::Binary(bytes) } if socket_id == id => {
                            if let Some((channel, bytes)) = bytes.split_first() { take(cx, Incoming::Message(*channel, bytes)); }
                        }
                        NetworkResponse::WsClosed { socket_id } | NetworkResponse::WsError { socket_id, .. } if socket_id == id => is_lost = true,
                        _ => {}
                    }
                }
                if is_lost {
                    take(cx, Incoming::Up(false));
                    // Nothing more is heard of this one.
                    *id = LiveId(0);
                    *retry = cx.start_timeout(RETRY);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_s_address_is_enough() {
        for (given, url) in [("192.0.2.7:8088", "ws://192.0.2.7:8088/ws/duck"), ("http://192.0.2.7/", "ws://192.0.2.7/ws/duck"), ("https://a.local:8448", "wss://a.local:8448/ws/duck"), ("ws://a/ws/other", "ws://a/ws/other")] {
            assert_eq!(super::socket_url(given), url);
        }
    }
}
