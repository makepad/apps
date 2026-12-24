//! Viewers a server in this process attaches to the live stream, and the request lines they send.
use super::*;
use std::sync::atomic::AtomicBool;

/// Longest request line a viewer may send, without its newline.
pub(super) const MAX_REQUEST_LINE: usize = 256;

impl Hub {
    /// Wakes every subscriber writer. Taking the lock orders this wake after a
    /// waiter's predicate check, so it cannot be missed.
    fn wake(&self) {
        drop(self.latest.lock().unwrap());
        self.changed.notify_all();
    }

    fn dispatch(&self, control: Control) {
        let sink = self.control.lock().unwrap().clone();
        let result = sink.map_or_else(|| Err("no instrument takes LAN controls".into()), |sink| sink(control));
        if let Err(error) = result {
            eprintln!("DSO TCP control {control:?}: {error}");
        }
    }
}

/// The control in one `CTL` request line, without its newline. Anything but exactly
/// one supported control with valid, finite settings is rejected.
pub(super) fn decode_control_line(line: &str) -> Option<Control> {
    let channel = |word: Option<&str>| match word? {
        "1" => Some(Channel::Ch1), "2" => Some(Channel::Ch2), "3" => Some(Channel::Ch3), "4" => Some(Channel::Ch4),
        _ => None,
    };
    let number = |word: Option<&str>| word?.parse::<f64>().ok().filter(|v| v.is_finite());
    let flag = |word: Option<&str>| match word? { "true" => Some(true), "false" => Some(false), _ => None };
    let mut words = line.strip_prefix("CTL ")?.split(' ');
    let control = match words.next()? {
        "toggle_channel" => Control::ToggleChannel(channel(words.next())?),
        "enable_pair" => Control::EnablePair(channel(words.next())?, channel(words.next())?),
        "channel" => Control::SelectChannel(channel(words.next())?),
        "focus_channel" => Control::FocusChannel(channel(words.next())?),
        "channel_enabled" => Control::ChannelEnabled(channel(words.next())?, flag(words.next())?),
        "channel_volts_div" => Control::ChannelVoltsPerDiv(channel(words.next())?, number(words.next())?),
        "channel_input_scale_step" => Control::ChannelInputScaleStep(channel(words.next())?, number(words.next())?),
        "channel_offset" => Control::ChannelOffset(channel(words.next())?, number(words.next())?),
        "channel_coupling" => Control::ChannelCoupling(channel(words.next())?, Coupling::parse(words.next()?).ok()?),
        "volts_div" => Control::VoltsPerDiv(number(words.next())?),
        "offset" => Control::OffsetVolts(number(words.next())?),
        "time_div" => Control::SecondsPerDiv(number(words.next())?),
        "delay" => Control::DelaySeconds(number(words.next())?),
        "coupling" => Control::Coupling(Coupling::parse(words.next()?).ok()?),
        "running" => Control::Running(flag(words.next())?),
        "trigger_level" => Control::TriggerLevel(number(words.next())?),
        "trigger_sweep" => Control::TriggerSweep(words.next()?.parse().ok()?),
        "trigger_slope" => Control::TriggerSlope(words.next()?.parse().ok()?),
        "trigger_source" => Control::TriggerSource(channel(words.next())?),
        "edge_criteria" => Control::EdgeCriteria(channel(words.next())?, words.next()?.parse().ok()?, number(words.next())?),
        "single" => Control::Single,
        "force" => Control::ForceTrigger,
        "autoset" => Control::Autoset,
        "clear_display" => Control::ClearDisplay,
        "reset_setup" => Control::DefaultSetup,
        _ => return None,
    };
    if words.next().is_some() {
        return None;
    }
    control.validate().ok()?;
    Some(control)
}

/// One remote viewer of the live stream, whatever carries it. The records are those a
/// stream socket gets. The thread that owns it waits in [`Self::next_record`], while the
/// viewer's request lines enter through [`Self::input`].
pub struct Viewer {
    input: ViewerInput,
    subscriber: Subscriber,
    pub(super) heartbeat: Instant,
    /// Counts an attached viewer. The stream sockets have their own limit.
    _attached: Subscription,
}

/// What one publication brings a viewer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// Settings and digital channels that changed. They are sent once, so they must arrive.
    pub states: Vec<u8>,
    /// The analog channels. The next one replaces it, so it may be lost.
    pub picture: Vec<u8>,
}

/// The request side of a [`Viewer`], usable from any thread.
#[derive(Clone)]
pub struct ViewerInput(pub(super) Arc<Peer>);

pub(super) struct Peer {
    hub: Arc<Hub>,
    requests: Mutex<Requests>,
    requested: AtomicBool,
    closed: AtomicBool,
    /// Nothing is sent before the viewer asked for envelopes: it takes no DSO1 or DSO2 records.
    negotiated: bool,
}

pub(super) static ATTACHED: AtomicUsize = AtomicUsize::new(0);

/// Attaches a viewer to this process's live stream. It gets its first record once its request
/// lines ask for DSO3 envelopes. None while the most viewers it serves are attached.
pub fn attach() -> Option<Viewer> { attach_to(hub()) }

pub(super) fn attach_to(hub: &Arc<Hub>) -> Option<Viewer> {
    ATTACHED.try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < MAX_CLIENTS).then_some(n + 1)).ok()?;
    let seen = hub.latest.lock().unwrap().generation;
    Some(Viewer::new(hub, seen, Subscription(true, &ATTACHED), true))
}

impl ViewerInput {
    /// Takes request lines or `CTL` controls. Overlong and unknown lines are ignored. The
    /// requests of one `text` take effect together. Never waits for the instrument.
    pub fn line(&self, text: &str) {
        self.0.lines(text.lines().filter(|line| line.len() <= MAX_REQUEST_LINE).map(str::as_bytes));
    }

    /// Ends the viewer. A waiting [`Viewer::next_record`] returns at once.
    pub fn close(&self) {
        self.0.closed.store(true, Ordering::Release);
        self.0.hub.wake();
    }

    pub fn is_closed(&self) -> bool { self.0.closed.load(Ordering::Acquire) }
}

impl Peer {
    /// Applies stream requests and submits controls. Other lines are ignored, and
    /// negotiation continues after them.
    pub(super) fn lines<'a>(&self, lines: impl Iterator<Item = &'a [u8]>) {
        if self.closed.load(Ordering::Acquire) { return; }
        let mut controls = Vec::new();
        let requested = {
            let mut requests = self.requests.lock().unwrap();
            let mut applied = false;
            for line in lines {
                if line.starts_with(b"CTL ") {
                    controls.extend(std::str::from_utf8(line).ok().and_then(decode_control_line));
                } else {
                    applied |= requests.apply(line);
                }
            }
            applied && (!self.negotiated || requests.version >= 3)
        };
        if requested {
            self.requested.store(true, Ordering::Release);
            self.hub.wake();
        }
        for control in controls { self.hub.dispatch(control); }
    }
}

impl Viewer {
    pub(super) fn new(hub: &Arc<Hub>, seen: u64, attached: Subscription, negotiated: bool) -> Self {
        Self {
            input: ViewerInput(Arc::new(Peer {
                hub: hub.clone(), requests: Mutex::new(Requests::NONE),
                requested: AtomicBool::new(false), closed: AtomicBool::new(false), negotiated,
            })),
            subscriber: Subscriber::new(seen),
            heartbeat: Instant::now() + HEARTBEAT,
            _attached: attached,
        }
    }

    pub fn input(&self) -> ViewerInput { self.input.clone() }

    /// Waits for the next publication and returns its records. States published since the
    /// previous call are skipped: only the newest is sent. None when `timeout` elapses
    /// first or the viewer is closed.
    pub fn next_record(&mut self, timeout: Duration) -> Option<Record> {
        let deadline = Instant::now() + timeout;
        let mut record = Record::default();
        while record == Record::default() {
            let published = self.next(Some(deadline))?;
            let (subscriber, epoch) = (&mut self.subscriber, self.input.0.hub.epoch);
            let written = subscriber.write_states(&mut record.states, &published)
                .and_then(|()| subscriber.write_logic(&mut record.states, &published))
                .and_then(|()| subscriber.write_picture(&mut record.picture, &published, epoch));
            if let Err(error) = written {
                eprintln!("DSO stream viewer: {error}");
                return None;
            }
        }
        Some(record)
    }

    /// Writes one pass of the subscriber, which can be empty, once there is news or a
    /// heartbeat is due. False when the viewer closed or `deadline` came first.
    #[cfg(any(makepad_os, test))]
    pub(super) fn write_next(&mut self, out: &mut impl Write, deadline: Option<Instant>) -> io::Result<bool> {
        let Some(published) = self.next(deadline) else { return Ok(false) };
        self.subscriber.write(out, published, self.input.0.hub.epoch)?;
        Ok(true)
    }

    fn next(&mut self, deadline: Option<Instant>) -> Option<Published> {
        let Self { input: ViewerInput(peer), subscriber, heartbeat, .. } = self;
        // Neither publications nor heartbeats are due before the viewer has said what it takes.
        let silent = peer.negotiated && subscriber.requests.version < 3;
        let until = match deadline {
            Some(deadline) if silent => deadline,
            Some(deadline) => deadline.min(*heartbeat),
            None => *heartbeat,
        };
        let latest = peer.hub.latest.lock().unwrap();
        let (latest, wait) = peer.hub.changed.wait_timeout_while(latest, until.saturating_duration_since(Instant::now()), |s| {
            (silent || subscriber.idle(s)) && !peer.requested.load(Ordering::Acquire) && !peer.closed.load(Ordering::Acquire)
        }).unwrap();
        let now = Instant::now();
        if peer.closed.load(Ordering::Acquire) || wait.timed_out() && (silent || now < *heartbeat) {
            return None;
        }
        *heartbeat = now + HEARTBEAT;
        if peer.requested.swap(false, Ordering::AcqRel) {
            let enveloped = subscriber.requests.version >= 3;
            subscriber.request(*peer.requests.lock().unwrap());
            // Envelopes start with the current acquisition, also on a stopped instrument.
            if !enveloped && subscriber.requests.version >= 3 { subscriber.seen = latest.generation.wrapping_sub(1); }
        }
        Some(subscriber.take(&latest))
    }
}

/// Whatever still holds the input cannot control the instrument after the viewer is gone.
impl Drop for Viewer {
    fn drop(&mut self) { self.input.close(); }
}
