//! Bonjour on the capture thread. Each reconnect resolves a fresh local SRV and A/AAAA
//! record; a failed or withdrawn address is never a permanent configuration.
use std::{
    collections::BTreeSet,
    ffi::{c_char, c_int, c_void, CStr, CString},
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
    ptr, slice,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const SERVICE: &CStr = c"_scpi-raw._tcp";
const DOMAIN: &CStr = c"local.";
const ADD: u32 = 2;
const MAX_RESULTS: usize = 32;

type ServiceRef = *mut c_void;
type BrowseReply = unsafe extern "C" fn(
    ServiceRef,
    u32,
    u32,
    i32,
    *const c_char,
    *const c_char,
    *const c_char,
    *mut c_void,
);
type ResolveReply = unsafe extern "C" fn(
    ServiceRef,
    u32,
    u32,
    i32,
    *const c_char,
    *const c_char,
    u16,
    u16,
    *const u8,
    *mut c_void,
);
type AddrReply =
    unsafe extern "C" fn(ServiceRef, u32, u32, i32, *const c_char, *const u8, u32, *mut c_void);

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

// dns_sd.h is part of the macOS SDK. Callbacks run synchronously on this thread
// inside ProcessResult. The per-operation Box remains alive until after deallocation.
#[link(name = "System")]
extern "C" {
    fn DNSServiceBrowse(
        r: *mut ServiceRef,
        flags: u32,
        iface: u32,
        typ: *const c_char,
        domain: *const c_char,
        cb: BrowseReply,
        ctx: *mut c_void,
    ) -> i32;
    fn DNSServiceResolve(
        r: *mut ServiceRef,
        flags: u32,
        iface: u32,
        name: *const c_char,
        typ: *const c_char,
        domain: *const c_char,
        cb: ResolveReply,
        ctx: *mut c_void,
    ) -> i32;
    fn DNSServiceGetAddrInfo(
        r: *mut ServiceRef,
        flags: u32,
        iface: u32,
        protocol: u32,
        host: *const c_char,
        cb: AddrReply,
        ctx: *mut c_void,
    ) -> i32;
    fn DNSServiceRefSockFD(r: ServiceRef) -> c_int;
    fn DNSServiceProcessResult(r: ServiceRef) -> i32;
    fn DNSServiceRefDeallocate(r: ServiceRef);
    fn poll(fds: *mut PollFd, count: u32, timeout_ms: c_int) -> c_int;
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Instance {
    name: CString,
    interface: u32,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Host {
    name: CString,
    port: u16,
    interface: u32,
}

struct Answers<T> {
    items: BTreeSet<T>,
    error: i32,
    port: u16, // SRV port for address callbacks (which receive no port).
}

impl<T: Ord> Answers<T> {
    fn update(&mut self, add: bool, item: T) {
        if !add {
            self.items.remove(&item);
        } else if self.items.len() < MAX_RESULTS {
            self.items.insert(item);
        }
    }
}

struct Query<T> {
    service: ServiceRef,
    answers: Box<Answers<T>>,
}

impl<T> Drop for Query<T> {
    fn drop(&mut self) {
        unsafe { DNSServiceRefDeallocate(self.service) }
    }
}

impl<T> Query<T> {
    fn start(
        port: u16,
        start: impl FnOnce(*mut ServiceRef, *mut c_void) -> i32,
    ) -> io::Result<Self> {
        let mut answers = Box::new(Answers {
            items: BTreeSet::new(),
            error: 0,
            port,
        });
        let mut service = ptr::null_mut();
        let code = start(&mut service, (&mut *answers as *mut Answers<T>).cast());
        if code != 0 {
            return Err(dns_error(code));
        }
        Ok(Self { service, answers })
    }
}

fn dns_error(code: i32) -> io::Error {
    match code {
        -65570 | -65555 => io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Allow Makepad DSO in macOS Local Network settings",
        ),
        _ => io::Error::other(format!("Bonjour error {code}")),
    }
}

fn scope_name(s: &[u8]) -> bool {
    let word: Vec<_> = s
        .split(|b| b.is_ascii_whitespace())
        .filter(|v| !v.is_empty())
        .take(3)
        .collect();
    matches!(word.as_slice(), [a, b, ..] if a.eq_ignore_ascii_case(b"OOS") && b.eq_ignore_ascii_case(b"DHO924S"))
        || matches!(word.as_slice(), [a, b, c] if a.eq_ignore_ascii_case(b"Rigol") && b.eq_ignore_ascii_case(b"DHO924S") && c.eq_ignore_ascii_case(b"OOS"))
}

// The newer announcer includes identity TXT. The older OOS GUI can advertise
// with empty TXT. Its branded service name and the subsequent hardware handshake
// still both have to match. A contradictory or truncated record is rejected.
fn scope_txt(mut raw: &[u8]) -> bool {
    while let Some((&size, rest)) = raw.split_first() {
        let Some((field, tail)) = rest.split_at_checked(size as usize) else {
            return false;
        };
        raw = tail;
        let key_end = field.iter().position(|b| *b == b'=').unwrap_or(field.len());
        let key = &field[..key_end];
        let val = field.get(key_end + 1..).unwrap_or_default();
        if (key.eq_ignore_ascii_case(b"manufacturer") && !val.eq_ignore_ascii_case(b"OOS"))
            || (key.eq_ignore_ascii_case(b"model") && !val.eq_ignore_ascii_case(b"DHO924S"))
        {
            return false;
        }
    }
    true
}

unsafe extern "C" fn browsed(
    _: ServiceRef,
    flags: u32,
    iface: u32,
    code: i32,
    name: *const c_char,
    _: *const c_char,
    _: *const c_char,
    ctx: *mut c_void,
) {
    let answers = &mut *ctx.cast::<Answers<Instance>>();
    if code != 0 {
        answers.error = code;
        return;
    }
    let name = CStr::from_ptr(name);
    if scope_name(name.to_bytes()) {
        answers.update(
            flags & ADD != 0,
            Instance {
                name: name.to_owned(),
                interface: iface,
            },
        );
    }
}

unsafe extern "C" fn resolved(
    _: ServiceRef,
    _: u32,
    iface: u32,
    code: i32,
    _: *const c_char,
    host: *const c_char,
    port: u16,
    len: u16,
    txt: *const u8,
    ctx: *mut c_void,
) {
    let answers = &mut *ctx.cast::<Answers<Host>>();
    if code != 0 {
        answers.error = code;
        return;
    }
    let txt = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(txt, len as usize)
    };
    let host = CStr::from_ptr(host);
    if port != 0 && scope_txt(txt) && host.to_bytes().to_ascii_lowercase().ends_with(b".local.") {
        answers.update(
            true,
            Host {
                name: host.to_owned(),
                port: u16::from_be(port),
                interface: iface,
            },
        );
    }
}

fn socket_address(raw: &[u8], port: u16, interface: u32) -> Option<SocketAddr> {
    // Darwin sockaddr's first two bytes are the length and address family.
    match raw.get(1)? {
        2 => Some(
            (
                Ipv4Addr::from(<[u8; 4]>::try_from(raw.get(4..8)?).ok()?),
                port,
            )
                .into(),
        ),
        30 => {
            let ip = Ipv6Addr::from(<[u8; 16]>::try_from(raw.get(8..24)?).ok()?);
            let scope = if ip.is_unicast_link_local() {
                interface
            } else {
                0
            };
            Some(SocketAddrV6::new(ip, port, 0, scope).into())
        }
        _ => None,
    }
}

unsafe extern "C" fn addressed(
    _: ServiceRef,
    flags: u32,
    iface: u32,
    code: i32,
    _: *const c_char,
    address: *const u8,
    _: u32,
    ctx: *mut c_void,
) {
    let answers = &mut *ctx.cast::<Answers<SocketAddr>>();
    if code != 0 {
        // A or AAAA can be absent independently.
        if code != -65554 {
            answers.error = code;
        }
        return;
    }
    let raw = slice::from_raw_parts(address, *address as usize);
    if let Some(addr) = socket_address(raw, answers.port, iface) {
        answers.update(flags & ADD != 0, addr);
    }
}

// Resolve candidates concurrently. Give sibling records a short coalescing window
// after the first success; a stale announcement cannot block a responsive peer.
fn collect<T: Ord>(
    mut queries: Vec<Query<T>>,
    stop: &AtomicBool,
    timeout: Duration,
) -> io::Result<BTreeSet<T>> {
    let mut deadline = Instant::now() + timeout;
    let mut fds: Vec<_> = queries
        .iter()
        .map(|op| PollFd {
            fd: unsafe { DNSServiceRefSockFD(op.service) },
            events: 1,
            revents: 0,
        })
        .collect();
    while !queries.is_empty() && Instant::now() < deadline {
        if stop.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(150));
        let count = unsafe {
            poll(
                fds.as_mut_ptr(),
                fds.len() as u32,
                wait.as_millis().max(1) as c_int,
            )
        };
        if count < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        for (op, fd) in queries.iter_mut().zip(&mut fds) {
            if fd.revents == 0 {
                continue;
            }
            let code = if fd.revents & 1 != 0 {
                unsafe { DNSServiceProcessResult(op.service) }
            } else {
                -65563
            };
            if code != 0 {
                op.answers.error = code;
            }
            if op.answers.error != 0 {
                fd.fd = -1;
            }
        }
        if queries.iter().all(|q| q.answers.error != 0) {
            return Err(dns_error(queries[0].answers.error));
        }
        if queries.iter().any(|q| !q.answers.items.is_empty()) {
            deadline = deadline.min(Instant::now() + Duration::from_millis(75));
        }
    }
    Ok(queries
        .iter_mut()
        .flat_map(|q| std::mem::take(&mut q.answers.items))
        .collect())
}

pub(super) fn endpoints(stop: &AtomicBool) -> io::Result<Vec<SocketAddr>> {
    let browser = Query::start(0, |op, ctx| unsafe {
        DNSServiceBrowse(op, 0, 0, SERVICE.as_ptr(), DOMAIN.as_ptr(), browsed, ctx)
    })?;
    let instances: BTreeSet<Instance> = collect(vec![browser], stop, Duration::from_secs(4))?;
    let mut resolvers = Vec::new();
    for i in instances {
        resolvers.push(Query::start(0, |op, ctx| unsafe {
            DNSServiceResolve(
                op,
                0,
                i.interface,
                i.name.as_ptr(),
                SERVICE.as_ptr(),
                DOMAIN.as_ptr(),
                resolved,
                ctx,
            )
        })?);
    }
    let hosts: BTreeSet<Host> = collect(resolvers, stop, Duration::from_millis(1600))?;
    let mut lookups = Vec::new();
    for h in hosts {
        lookups.push(Query::start(h.port, |op, ctx| unsafe {
            DNSServiceGetAddrInfo(op, 0, h.interface, 3, h.name.as_ptr(), addressed, ctx)
        })?);
    }
    Ok(collect(lookups, stop, Duration::from_millis(1600))?
        .into_iter()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_both_oos_advertisements_and_respects_txt_identity() {
        assert!(scope_name(b"OOS DHO924S dho924s-unit"));
        assert!(scope_name(b"Rigol DHO924S OOS (201023)"));
        assert!(!scope_name(b"RIGOL DHO924S"));
        assert!(!scope_name(b"OOS DHO924SPLUS other"));
        assert!(scope_txt(b"\x10mAnuFaCtUrEr=OOS\x0dmodel=DHO924S"));
        assert!(scope_txt(b"\0"));
        assert!(!scope_txt(b"\x12manufacturer=RIGOL"));
        assert!(!scope_txt(b"\x0bmodel=OTHER"));
        assert!(!scope_txt(b"\x10model=DHO924S"));
    }

    #[test]
    fn coalesces_aliases_withdraws_addresses_and_preserves_ipv6_link_scope() {
        let mut answers = Answers {
            items: BTreeSet::new(),
            error: 0,
            port: 4567,
        };
        let mut raw = [0u8; 28];
        raw[0] = 16;
        raw[1] = 2;
        raw[4..8].copy_from_slice(&[192, 0, 2, 5]);
        let old = socket_address(&raw, 4567, 10).unwrap();
        answers.update(true, old);
        answers.update(true, old);
        assert_eq!(answers.items.len(), 1);
        answers.update(false, old);
        raw[7] = 42;
        answers.update(true, socket_address(&raw, 4567, 10).unwrap());
        assert_eq!(
            answers.items.into_iter().collect::<Vec<_>>(),
            vec!["192.0.2.42:4567".parse::<SocketAddr>().unwrap()]
        );
        raw[0] = 28;
        raw[1] = 30;
        raw[8] = 0xfe;
        raw[9] = 0x80;
        raw[23] = 1;
        assert_eq!(
            socket_address(&raw, 4567, 10).unwrap().to_string(),
            "[fe80::1%10]:4567"
        );
    }
}
