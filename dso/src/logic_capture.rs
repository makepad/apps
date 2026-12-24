//! Optional logic acquisition uses a private read-only TCP connection to the same
//! verified OOS endpoint. LA queries have their own source and never change WAV:SOUR.
use super::*;
use std::io::ErrorKind;

#[derive(Debug)]
pub struct LogicTrace {
    pub words: Vec<u16>,
    pub x_increment: f64,
    pub x_origin: f64,
    pub hardware_frames: u64,
}

#[derive(Debug, Clone)]
pub struct LogicSnapshot {
    pub enabled: Option<bool>,
    pub lines: u16,
    pub thresholds: Option<[f64; 2]>,
    pub probe: Option<bool>,
    pub trace: Option<Arc<LogicTrace>>,
    pub status: String,
}

impl Default for LogicSnapshot {
    fn default() -> Self {
        Self { enabled: None, lines: 0, thresholds: None, probe: None, trace: None,
            status: "Waiting for logic analyzer status".into() }
    }
}

#[derive(Default)]
struct State {
    session: u64,
    revision: u64,
    watched: bool,
    latest: Arc<LogicSnapshot>,
}

/// The last field: this process acquires, so what the bus shows also goes to stream subscribers.
#[derive(Default)]
pub(super) struct LogicBus(Mutex<State>, std::sync::Condvar, bool);

impl LogicBus {
    pub(super) fn new(publish_stream: bool) -> Self { Self(Default::default(), Default::default(), publish_stream) }

    /// The bus lock orders publications of its several threads.
    fn show(&self, state: &mut State, next: LogicSnapshot) {
        state.latest = Arc::new(next);
        if self.2 { crate::stream::publish_logic(state.latest.clone()); }
    }

    pub(super) fn watch(&self, watched: bool) {
        let mut state = self.0.lock().unwrap();
        if state.watched != watched {
            state.watched = watched;
            state.revision = state.revision.wrapping_add(1);
            self.1.notify_all();
        }
    }

    pub(super) fn settings_changed(&self) {
        let mut state = self.0.lock().unwrap();
        state.revision = state.revision.wrapping_add(1);
        self.1.notify_all();
    }

    pub(super) fn watched(&self) -> bool { self.0.lock().unwrap().watched }
    pub(super) fn latest(&self) -> Arc<LogicSnapshot> { self.0.lock().unwrap().latest.clone() }

    pub(super) fn publish_remote(&self, snapshot: LogicSnapshot) {
        self.show(&mut self.0.lock().unwrap(), snapshot);
    }

    pub(super) fn reset(&self) {
        let mut state = self.0.lock().unwrap();
        state.session = state.session.wrapping_add(1);
        self.show(&mut state, Default::default());
        self.1.notify_all();
    }
}

pub(super) struct Session {
    bus: Arc<LogicBus>,
    session: u64,
    started: bool,
}

impl Session {
    pub(super) fn new(bus: &Arc<LogicBus>) -> Self {
        bus.reset();
        let session = bus.0.lock().unwrap().session;
        Self { bus: bus.clone(), session, started: false }
    }

    pub(super) fn poll(&mut self, endpoint: SocketAddr, serial: &str) {
        if self.started || !self.bus.watched() { return; }
        let bus = self.bus.clone();
        let serial = serial.to_owned();
        let session = self.session;
        match thread::Builder::new().name("dso-logic".into()).spawn(move || worker(&bus, session, endpoint, &serial)) {
            Ok(_) => self.started = true,
            Err(e) => self.bus.publish_remote(LogicSnapshot { status: e.to_string(), ..Default::default() }),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) { self.bus.reset(); }
}

fn worker(bus: &LogicBus, session: u64, endpoint: SocketAddr, serial: &str) {
    let mut socket = None;
    let mut revision = None;
    loop {
        let (current, previous) = {
            let mut state = bus.0.lock().unwrap();
            if !state.watched {
                socket = None;
                state = bus.1.wait_while(state, |s| s.session == session && !s.watched).unwrap();
            }
            if state.session != session { break; }
            (state.revision, state.latest.clone())
        };
        let result = (|| {
            if socket.is_none() {
                let tcp = TcpStream::connect_timeout(&endpoint, TIMEOUT)?;
                tcp.set_read_timeout(Some(TIMEOUT))?;
                tcp.set_write_timeout(Some(TIMEOUT))?;
                tcp.set_nodelay(true)?;
                let mut input = BufReader::new(tcp);
                if check_instrument(&mut input)? != serial { return Err(invalid("Logic endpoint identity changed")); }
                socket = Some(input);
            }
            read_logic(socket.as_mut().unwrap(), (revision == Some(current)).then_some(&*previous))
        })();
        let (next, delay) = match result {
            Ok(s) => {
                let bytes = s.trace.as_ref().map_or(0, |t| t.words.len() * 2);
                let ms = (bytes / 12_000).clamp(150, 2000);
                (s, Duration::from_millis(ms as u64))
            }
            Err(e) => {
                socket = None;
                (LogicSnapshot { status: format!("Logic analyzer: {e}"), ..Default::default() }, Duration::from_millis(700))
            }
        };
        {
            let mut state = bus.0.lock().unwrap();
            if state.session != session { break; }
            if state.watched && state.revision == current {
                // Stream subscribers receive an update only when settings, data or availability change.
                let old = &state.latest;
                if old.enabled != next.enabled || old.lines != next.lines || old.thresholds != next.thresholds ||
                   old.probe != next.probe || old.status != next.status ||
                   !match (&old.trace, &next.trace) {
                       (Some(a), Some(b)) => Arc::ptr_eq(a, b), (None, None) => true, _ => false,
                   } { bus.show(&mut state, next); }
            }
            revision = Some(current);
            drop(bus.1.wait_timeout_while(state, delay, |s| s.session == session && s.revision == current).unwrap());
        }
    }
}

pub(super) fn probe_status(text: &str) -> Option<bool> {
    match field(text, "la_probe")? { "present" => Some(true), "absent" => Some(false), _ => None }
}

fn field<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let mut words = s.split_ascii_whitespace();
    words.find(|&w| w == name)?;
    words.next()
}

fn bit(s: &str) -> io::Result<bool> {
    match s { "0" => Ok(false), "1" => Ok(true), _ => Err(invalid(format!("Invalid LA status: {s}"))) }
}

const CONFIG: &str = concat!(
    ":SYST:STAT?;:LA:STAT?;",
    ":LA:DIG0:DISP?;:LA:DIG1:DISP?;:LA:DIG2:DISP?;:LA:DIG3:DISP?;",
    ":LA:DIG4:DISP?;:LA:DIG5:DISP?;:LA:DIG6:DISP?;:LA:DIG7:DISP?;",
    ":LA:DIG8:DISP?;:LA:DIG9:DISP?;:LA:DIG10:DISP?;:LA:DIG11:DISP?;",
    ":LA:DIG12:DISP?;:LA:DIG13:DISP?;:LA:DIG14:DISP?;:LA:DIG15:DISP?;",
    ":LA:POD1:THR?;:LA:POD2:THR?\n"
);

// OOS's TCP response limit also bounds the LA reader. Decode in chunks to avoid
// allocating both a second full byte buffer and the returned u16 record.
pub(crate) const MAX_LOGIC_WORDS: usize = (RESPONSE_LIMIT - 8192) / 2;

fn read_logic(input: &mut BufReader<TcpStream>, previous: Option<&LogicSnapshot>) -> io::Result<LogicSnapshot> {
    input.get_mut().write_all(CONFIG.as_bytes())?;
    let mut response = Response { input, scratch: Vec::new() };
    let status = response.field(b';')?;
    let count = hardware_counter(status)?;
    let probe = probe_status(status);
    let points = field(status, "la_points").and_then(|s| s.parse::<usize>().ok());
    let enabled = bit(response.field(b';')?)?;
    let mut lines = 0u16;
    for n in 0..16 { lines |= u16::from(bit(response.field(b';')?)?) << n; }
    let thresholds = [finite(response.field(b';')?, "low pod threshold")?, finite(response.field(b'\n')?, "high pod threshold")?];
    let mut snapshot = LogicSnapshot { enabled: Some(enabled), lines, thresholds: Some(thresholds), probe, trace: None, status: String::new() };
    if probe == Some(false) { snapshot.status = "No logic probe connected".into(); }
    else if !enabled { snapshot.status = "Logic acquisition is off".into(); }
    else if points == Some(0) { snapshot.status = "Waiting for a digital acquisition".into(); }
    else if points.is_some_and(|n| n > MAX_LOGIC_WORDS) { snapshot.status = "Digital record exceeds the SCPI block limit".into(); }
    else if let Some(trace) = previous.filter(|p| p.enabled == Some(true)).and_then(|p| p.trace.as_ref())
        .filter(|t| t.hardware_frames == count && points.is_none_or(|n| n == t.words.len())) {
        snapshot.trace = Some(trace.clone());
    } else {
        // Older OOS does not report the length in :SYST:STAT?. Query first so a deep
        // record can be refused without requesting an oversized network response.
        if points.is_none() {
            input.get_mut().write_all(b":LA:PRE?\n")?;
            let mut reply = Response { input, scratch: Vec::new() };
            let n = preamble(reply.field(b'\n')?)?.map(|p| p.0);
            if n.is_none() {
                // Stock OOS enqueues -230 on an empty record. Read and report it;
                // do not send DATA? (which would enqueue a second error).
                input.get_mut().write_all(b":SYST:ERR?\n")?;
                let mut reply = Response { input, scratch: Vec::new() };
                let error = reply.field(b'\n')?;
                snapshot.status = if error.starts_with("-230,") { "Waiting for a digital acquisition".into() } else { format!("Logic analyzer: {error}") };
                return Ok(snapshot);
            }
        }
        // All three replies come from one synchronous OOS SCPI program. The
        // preamble paired with DATA is authoritative even after a mode change.
        input.get_mut().write_all(b":SYST:STAT?;:LA:PRE?;:LA:DATA?\n")?;
        let mut reply = Response { input, scratch: Vec::new() };
        let id = hardware_counter(reply.field(b';')?)?;
        let record = preamble(reply.field(b';')?)?;
        let words = read_words(reply.input, record.map_or(0, |p| p.0))?;
        if let Some((_, x_increment, x_origin)) = record {
            snapshot.trace = Some(Arc::new(LogicTrace { words, x_increment, x_origin, hardware_frames: id }));
        }
    }
    if snapshot.status.is_empty() {
        snapshot.status = if snapshot.trace.is_some() { "Digital acquisition" } else { "Waiting for a digital acquisition" }.into();
    }
    Ok(snapshot)
}

fn preamble(s: &str) -> io::Result<Option<(usize, f64, f64)>> {
    if s == "0" { return Ok(None); }
    let mut p = s.split(',');
    let n = p.next().and_then(|s| s.parse::<usize>().ok()).ok_or_else(|| invalid("Invalid digital sample count"))?;
    if n > MAX_LOGIC_WORDS { return Err(invalid("Digital record exceeds the SCPI block limit")); }
    let dt = positive(p.next().unwrap_or(""), "digital sample interval")?;
    let t0 = finite(p.next().unwrap_or(""), "digital origin")?;
    if p.next().is_some() { return Err(invalid("Unexpected digital preamble")); }
    Ok((n != 0).then_some((n,dt,t0)))
}

fn read_words(r: &mut impl Read, points: usize) -> io::Result<Vec<u16>> {
    let mut prefix = [0; 2];
    r.read_exact(&mut prefix)?;
    if prefix[0] != b'#' || !(b'1'..=b'9').contains(&prefix[1]) { return Err(invalid("Invalid digital block header")); }
    let mut digits = [0; 9];
    let digits = &mut digits[..usize::from(prefix[1]-b'0')];
    r.read_exact(digits)?;
    let len = std::str::from_utf8(digits).ok().filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<usize>().ok());
    if points > MAX_LOGIC_WORDS || len != points.checked_mul(2) { return Err(invalid("Digital block length disagrees with the preamble")); }
    let mut words = Vec::with_capacity(points);
    let mut block = [0u8; 8192];
    while words.len() < points {
        let n = (points-words.len()).min(block.len()/2)*2;
        r.read_exact(&mut block[..n])?;
        words.extend(block[..n].chunks_exact(2).map(|b| u16::from_le_bytes([b[0],b[1]])));
    }
    let mut end = [0u8]; r.read_exact(&mut end)?;
    if end == [b'\r'] { r.read_exact(&mut end)?; }
    if end != [b'\n'] { return Err(io::Error::new(ErrorKind::InvalidData, "Missing digital block terminator")); }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expectation(socket: &mut BufReader<TcpStream>, request: &str, response: &[u8]) {
        let mut received = String::new();
        socket.read_line(&mut received).unwrap();
        assert_eq!(received, request);
        for piece in response.chunks(3) { socket.get_mut().write_all(piece).unwrap(); }
    }

    #[test]
    fn real_scpi_shape_tracks_probe_bin_timing_all_bits_and_duplicate_hardware_ids() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut s = BufReader::new(listener.accept().unwrap().0);
            s.get_mut().set_nodelay(true).unwrap();
            let config = |probe, enabled, id, points| format!("scope hw frames {id} la_probe {probe} la_points {points};{enabled};1;0;0;0;0;0;0;0;1;0;0;0;0;0;0;1;1.4;-0.75\n");
            expectation(&mut s, CONFIG, config("absent", 0, 4, 0).as_bytes());
            expectation(&mut s, CONFIG, config("present", 0, 5, 0).as_bytes());
            expectation(&mut s, CONFIG, config("present", 1, 6, 5).as_bytes());
            let mut digital = b"scope hw frames 7 la_probe present la_points 5;5,1e-8,-3e-8;#210".to_vec();
            for value in [0u16, 1, 0x0100, 0x8000, 0xffff] { digital.extend_from_slice(&value.to_le_bytes()); }
            digital.push(b'\n');
            expectation(&mut s, ":SYST:STAT?;:LA:PRE?;:LA:DATA?\n", &digital);
            expectation(&mut s, CONFIG, config("present", 1, 7, 5).as_bytes());
            expectation(&mut s, CONFIG, config("present", 1, 9, 0).as_bytes());
        });
        let mut s = BufReader::new(TcpStream::connect(address).unwrap());
        s.get_mut().set_read_timeout(Some(TIMEOUT)).unwrap();
        let absent = read_logic(&mut s, None).unwrap();
        assert_eq!(absent.probe, Some(false)); assert!(absent.trace.is_none());
        let off = read_logic(&mut s, Some(&absent)).unwrap();
        assert_eq!(off.probe, Some(true)); assert_eq!(off.enabled, Some(false));
        let sample = read_logic(&mut s, Some(&off)).unwrap();
        assert_eq!(sample.lines, 0x8101); assert_eq!(sample.thresholds, Some([1.4,-0.75]));
        let trace = sample.trace.as_ref().unwrap();
        assert_eq!(trace.words, [0,1,256,32768,65535]);
        assert_eq!((trace.hardware_frames,trace.x_increment,trace.x_origin), (7,1e-8,-3e-8));
        let repeated = read_logic(&mut s, Some(&sample)).unwrap();
        assert!(Arc::ptr_eq(trace,repeated.trace.as_ref().unwrap()));
        assert!(read_logic(&mut s, Some(&repeated)).unwrap().trace.is_none());
        server.join().unwrap();
    }

    #[test]
    fn rejects_timing_invalid_sizes_and_truncated_blocks() {
        for p in ["2,0,1", "2,NaN,1", "2,0.1,inf", "34000000,1,0", "2,1,0,bad"] {
            assert!(preamble(p).is_err(), "{p}");
        }
        assert!(read_words(&mut &b"#14\x00\x80"[..],2).is_err());
        assert!(read_words(&mut &b"#18"[..],2).is_err());
        assert_eq!(read_words(&mut &b"#12\x34\x12\r\n"[..],1).unwrap(), [0x1234]);
    }
}
