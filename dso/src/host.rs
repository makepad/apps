//! What the instrument needs from its host system, with stand-ins for what a browser
//! does not have. `wasm32-unknown-unknown` has no std clock (reading it panics) and no
//! Unix sockets, so shared code takes both from here and stays the same on every host.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::{os::unix::net::UnixStream, time::Instant};
#[cfg(target_arch = "wasm32")]
pub(crate) use web::*;

/// Time since the Unix epoch.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn unix_time() -> std::time::Duration {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
}

/// A child process's standard input or output on a connected socket.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stdio(socket: UnixStream) -> std::process::Stdio {
    std::os::fd::OwnedFd::from(socket).into()
}

#[cfg(target_arch = "wasm32")]
mod web {
    use makepad_widgets::Cx;
    use std::{
        io::{self, Read, Write},
        net::{Shutdown, SocketAddr, TcpListener, TcpStream},
        ops::{Add, AddAssign, Sub},
        path::Path,
        process::Stdio,
        time::Duration,
    };

    pub(crate) fn unix_time() -> Duration {
        Duration::from_secs_f64(Cx::time_now().max(0.0))
    }

    /// `std::time::Instant` on the page's monotonic clock.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Instant(Duration);

    impl Instant {
        pub fn now() -> Self { Self(Duration::from_secs_f64(Cx::monotonic_now().max(0.0))) }
        pub fn elapsed(&self) -> Duration { Self::now().duration_since(*self) }
        pub fn duration_since(&self, earlier: Self) -> Duration { self.saturating_duration_since(earlier) }
        pub fn saturating_duration_since(&self, earlier: Self) -> Duration { self.0.saturating_sub(earlier.0) }
        pub fn checked_duration_since(&self, earlier: Self) -> Option<Duration> { self.0.checked_sub(earlier.0) }
        pub fn checked_add(&self, span: Duration) -> Option<Self> { self.0.checked_add(span).map(Self) }
        pub fn checked_sub(&self, span: Duration) -> Option<Self> { self.0.checked_sub(span).map(Self) }
    }
    impl Add<Duration> for Instant {
        type Output = Self;
        fn add(self, span: Duration) -> Self { Self(self.0 + span) }
    }
    impl AddAssign<Duration> for Instant {
        fn add_assign(&mut self, span: Duration) { self.0 += span; }
    }
    impl Sub for Instant {
        type Output = Duration;
        fn sub(self, earlier: Self) -> Duration { self.saturating_duration_since(earlier) }
    }

    pub(crate) fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "Not available in the browser")
    }

    /// Unix sockets, which no browser can open: connecting always fails.
    #[derive(Debug)]
    pub(crate) struct UnixStream(TcpStream);

    impl UnixStream {
        pub fn connect(_path: impl AsRef<Path>) -> io::Result<Self> { Err(unsupported()).map(Self) }
        pub fn pair() -> io::Result<(Self, Self)> { Err(unsupported()) }
        pub fn try_clone(&self) -> io::Result<Self> { self.0.try_clone().map(Self) }
        pub fn set_nonblocking(&self, on: bool) -> io::Result<()> { self.0.set_nonblocking(on) }
        pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> { self.0.set_read_timeout(timeout) }
        pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> { self.0.set_write_timeout(timeout) }
        pub fn shutdown(&self, how: Shutdown) -> io::Result<()> { self.0.shutdown(how) }
    }
    impl Read for UnixStream {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.0.read(bytes) }
    }
    impl Write for UnixStream {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.0.write(bytes) }
        fn flush(&mut self) -> io::Result<()> { self.0.flush() }
    }
    pub(crate) fn stdio(_socket: UnixStream) -> Stdio { Stdio::null() }

    /// The listening side of [`UnixStream`], which cannot be bound either.
    pub(crate) struct UnixListener(TcpListener);

    impl UnixListener {
        pub fn bind(_path: impl AsRef<Path>) -> io::Result<Self> { Err(unsupported()).map(Self) }
        pub fn incoming(&self) -> impl Iterator<Item = io::Result<UnixStream>> + '_ {
            self.0.incoming().map(|stream| stream.map(UnixStream))
        }
        pub fn accept(&self) -> io::Result<(UnixStream, SocketAddr)> {
            self.0.accept().map(|(stream, from)| (UnixStream(stream), from))
        }
        pub fn set_nonblocking(&self, on: bool) -> io::Result<()> { self.0.set_nonblocking(on) }
    }
}
