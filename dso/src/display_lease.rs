//! The physical display keeps its last scanout while one local GPU owner is active.
//! A heartbeat is local to the kernel network namespace, across the two chroots.
#[cfg(all(target_os = "linux", not(makepad_os)))]
mod linux {
    use makepad_widgets::SignalToUI;
    use std::{
        io::{self, Read, Write},
        os::{
            fd::AsRawFd,
            linux::net::SocketAddrExt,
            unix::net::{SocketAddr, UnixListener, UnixStream},
        },
        sync::{
            atomic::{AtomicBool, Ordering},
            Mutex, Once,
        },
        time::{Duration, Instant},
    };

    const ENDPOINT: &[u8] = b"makepad-rigol-display-lease-v1";
    const TIMEOUT: Duration = Duration::from_secs(3);
    static START: Once = Once::new();
    static LEASE: Lease = Lease::new();

    struct Lease {
        held: AtomicBool,
        pending: Mutex<Option<UnixStream>>,
    }
    impl Lease {
        const fn new() -> Self {
            Self {
                held: AtomicBool::new(false),
                pending: Mutex::new(None),
            }
        }
        fn acquire(&self, socket: &UnixStream) -> io::Result<()> {
            *self.pending.lock().unwrap() = Some(socket.try_clone()?);
            self.held.store(true, Ordering::Release);
            SignalToUI::set_ui_signal();
            Ok(())
        }
        fn release(&self) {
            let mut reply = self.pending.lock().unwrap();
            self.held.store(false, Ordering::Release);
            *reply = None;
            SignalToUI::set_ui_signal();
        }
        fn ready(&self) {
            let mut pending = self.pending.lock().unwrap();
            if let Some(socket) = pending.as_mut() {
                match socket.write(b"P") {
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock
                            || e.kind() == io::ErrorKind::Interrupted => {}
                    _ => *pending = None,
                }
            }
        }
    }
    pub(super) fn requested() -> bool {
        LEASE.held.load(Ordering::Acquire)
    }
    pub(super) fn ready() {
        LEASE.ready();
    }
    pub(super) fn awaiting_ack() -> bool {
        LEASE.pending.lock().unwrap().is_some()
    }

    pub(super) fn start() {
        START.call_once(|| {
            if let Err(e) = std::thread::Builder::new()
                .name("dso-display-lease".into())
                .spawn(|| {
                    let mut last_error = None;
                    loop {
                        let result = SocketAddr::from_abstract_name(ENDPOINT)
                            .and_then(|addr| UnixListener::bind_addr(&addr))
                            .and_then(|listener| serve(listener, &LEASE, TIMEOUT, allowed));
                        if let Err(e) = result {
                            LEASE.release();
                            if last_error != Some(e.kind()) {
                                eprintln!("DSO display lease unavailable: {e}");
                                last_error = Some(e.kind());
                            }
                        }
                        // The previous physical app can still own the address during a restart.
                        std::thread::sleep(Duration::from_secs(1));
                    }
                })
            {
                eprintln!("DSO display lease thread unavailable: {e}");
            }
        });
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, data: *mut std::ffi::c_void, len: *mut u32) -> i32;
        #[link_name = "poll"]
        fn poll_fds(fds: *mut PollFd, nfds: usize, millis: i32) -> i32;
    }
    fn allowed(socket: &UnixStream) -> bool {
        let mut cred = [0i32; 3];
        let mut len = std::mem::size_of_val(&cred) as u32;
        // SO_PEERCRED on Linux provides pid, effective uid and gid at connect time.
        let res = unsafe { getsockopt(socket.as_raw_fd(), 1, 17, cred.as_mut_ptr().cast(), &mut len) };
        res == 0 && len == 12 && cred[0] > 0 && matches!(cred[1], 0 | 1701)
    }
    fn serve(
        listener: UnixListener,
        lease: &Lease,
        timeout: Duration,
        authorize: fn(&UnixStream) -> bool,
    ) -> io::Result<()> {
        loop {
            let (socket, _) = match listener.accept() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if !authorize(&socket) {
                continue;
            }
            let _ = owner(&listener, socket, lease, timeout);
            if lease.held.load(Ordering::Acquire) {
                lease.release();
            }
        }
    }
    fn owner(
        listener: &UnixListener,
        mut peer: UnixStream,
        lease: &Lease,
        timeout: Duration,
    ) -> io::Result<()> {
        peer.set_nonblocking(true)?;
        let mut until = Instant::now() + timeout;
        let mut fds = [
            PollFd {
                fd: peer.as_raw_fd(),
                events: 1,
                revents: 0,
            },
            PollFd {
                fd: listener.as_raw_fd(),
                events: 1,
                revents: 0,
            },
        ];
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            let res = unsafe { poll_fds(fds.as_mut_ptr(), fds.len(), left.as_millis().max(1) as i32) };
            if res == -1 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if fds[0].revents != 0 {
                let mut bytes = [0; 32];
                match peer.read(&mut bytes) {
                    Ok(0) => return Ok(()),
                    Ok(n) if bytes[..n].iter().all(|b| *b == b'D') => {
                        if !lease.held.load(Ordering::Acquire) {
                            lease.acquire(&peer)?;
                        }
                        until = Instant::now() + timeout;
                    }
                    Ok(_) => return Ok(()),
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock
                            || e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            // Keep the socket exclusive; queued heartbeats never become a later lease.
            if fds[1].revents != 0 {
                let (mut other, _) = listener.accept()?;
                other.set_nonblocking(true)?;
                let _ = other.write(b"B");
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn idle_refresh_expiry_eof_and_exclusion() {
            let addr =
                SocketAddr::from_abstract_name(format!("dso-test-{}-display-lease", std::process::id()))
                    .unwrap();
            let listener = UnixListener::bind_addr(&addr).unwrap();
            let lease = std::sync::Arc::new(Lease::new());
            let server = lease.clone();
            let timeout = Duration::from_millis(350);
            let worker = std::thread::spawn(move || {
                for _ in 0..3 {
                    let (peer, _) = listener.accept().unwrap();
                    owner(&listener, peer, &server, timeout).unwrap();
                    server.release();
                }
            });
            let connect = || UnixStream::connect_addr(&addr).unwrap();
            let wait = |held| {
                let end = Instant::now() + Duration::from_secs(2);
                while lease.held.load(Ordering::Acquire) != held {
                    assert!(Instant::now() < end);
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            let mut first = connect();
            first.write_all(b"D").unwrap();
            wait(true);
            lease.ready();
            first.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            let mut byte = [0; 1];
            first.read_exact(&mut byte).unwrap();
            assert_eq!(byte, *b"P");
            let mut overlapping = connect();
            overlapping
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            overlapping.read_exact(&mut byte).unwrap();
            assert_eq!(byte, *b"B");
            for _ in 0..3 {
                std::thread::sleep(Duration::from_millis(140));
                first.write_all(b"D").unwrap();
            }
            assert!(lease.held.load(Ordering::Acquire));
            wait(false);
            let mut next = connect();
            next.write_all(b"D").unwrap();
            wait(true);
            drop(next);
            wait(false);
            let mut invalid = connect();
            invalid.write_all(b"X").unwrap();
            drop(invalid);
            worker.join().unwrap();
            assert!(!lease.held.load(Ordering::Acquire));
        }
    }
}

pub fn start() {
    #[cfg(all(target_os = "linux", not(makepad_os)))]
    linux::start();
}
pub fn requested() -> bool {
    #[cfg(all(target_os = "linux", not(makepad_os)))]
    {
        linux::requested()
    }
    #[cfg(not(all(target_os = "linux", not(makepad_os))))]
    {
        false
    }
}
pub fn ready() {
    #[cfg(all(target_os = "linux", not(makepad_os)))]
    linux::ready();
}
pub fn awaiting_ack() -> bool {
    #[cfg(all(target_os = "linux", not(makepad_os)))]
    {
        linux::awaiting_ack()
    }
    #[cfg(not(all(target_os = "linux", not(makepad_os))))]
    {
        false
    }
}
