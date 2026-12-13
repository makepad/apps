//! Cooperate with the local WM while it presents the synchronized physical image.
//! This private socketpair carries display eligibility and presentation state only.
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    os::{fd::{AsFd, OwnedFd}, unix::net::UnixStream},
};

struct Worker {
    link: UnixStream,
    last_allowed: Option<bool>,
    paused: bool,
}

impl Worker {
    fn attach() -> Option<Self> {
        if std::env::var_os("MAKEPAD_DSO_WM_VIEW").is_none() { return None; }
        let fd: OwnedFd = std::io::stdin().as_fd().try_clone_to_owned().ok()?;
        let link = UnixStream::from(fd);
        link.peer_addr().ok()?;
        link.set_nonblocking(true).ok()?;
        Some(Self { link, last_allowed: None, paused: false })
    }

    fn observe(&mut self, allowed: bool) -> io::Result<bool> {
        if self.last_allowed != Some(allowed) {
            match self.link.write(&[if allowed { b'P' } else { b'N' }]) {
                Ok(1) => self.last_allowed = Some(allowed),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                _ => return Err(io::Error::other("WM viewer closed")),
            }
        }
        let mut command = [0; 16];
        loop {
            match self.link.read(&mut command) {
                Ok(0) => return Err(io::Error::other("WM viewer closed")),
                Ok(n) => for c in &command[..n] {
                    self.paused = match c {
                        b'M' => true,
                        b'W' => false,
                        _ => return Err(io::Error::other("unknown WM display request")),
                    };
                },
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(allowed && self.paused)
    }
}

thread_local! { static WORKER: RefCell<Option<Worker>> = RefCell::new(Worker::attach()); }

pub fn held(allowed: bool) -> bool {
    WORKER.with_borrow_mut(|worker| {
        let Some(link) = worker.as_mut() else { return false };
        match link.observe(allowed) {
            Ok(held) => held,
            Err(_) => { *worker = None; false }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_or_disconnected_worker_regains_native_rendering() {
        let (mut wm, link) = UnixStream::pair().unwrap();
        link.set_nonblocking(true).unwrap();
        let mut view=Worker {link, last_allowed:None, paused:false};
        let mut reply=[0];
        assert!(!view.observe(true).unwrap());
        wm.read_exact(&mut reply).unwrap(); assert_eq!(reply, [b'P']);
        wm.write_all(b"M").unwrap(); assert!(view.observe(true).unwrap());
        assert!(!view.observe(false).unwrap());
        wm.read_exact(&mut reply).unwrap(); assert_eq!(reply, [b'N']);
        wm.write_all(b"W").unwrap(); assert!(!view.observe(true).unwrap());
        drop(wm);
        assert!(view.observe(true).is_err());
    }
}
