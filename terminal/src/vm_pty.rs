//! MakepadOS sessions use a private Linux serial console on the PTY reader
//! thread. Host paths, environment and command lines never enter the guest.
//! A machine without a guest to run gets the [`NativeShell`] instead.
use crate::native_shell::NativeShell;
use makepad_widgets::makepad_platform::thread::SignalToUI;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::Duration;

#[cfg(makepad_os)]
fn console(op: u32, bytes: &mut [u8]) -> isize {
    extern "C" {
        fn mkp_linux_console(op: u32, buf: *mut u8, len: usize) -> isize;
    }
    // SAFETY: this reader owns the buffer for the entire synchronous call.
    unsafe { mkp_linux_console(op, bytes.as_mut_ptr(), bytes.len()) }
}

#[cfg(all(test, not(makepad_os)))]
fn console(_: u32, _: &mut [u8]) -> isize {
    unreachable!("native terminals use their host PTY")
}

pub struct Pty {
    input: SyncSender<Vec<u8>>,
    closed: Arc<AtomicBool>,
    reader: Option<PtyReader>,
}

pub struct PtyReader {
    input: Receiver<Vec<u8>>,
    closed: Arc<AtomicBool>,
    started: bool,
    pending: Vec<u8>,
    sent: usize,
    /// Reads the guest's console has answered, up to 2.
    answers: u8,
    shell: Option<NativeShell>,
}

pub struct PtyWriter {
    input: SyncSender<Vec<u8>>,
    pending: Vec<u8>,
}

impl Pty {
    pub fn spawn(
        _cols: u16, _rows: u16, _shell: Option<&str>, _command: Option<&str>,
        _env: &[(&str, &str)], _cwd: Option<&Path>,
    ) -> io::Result<Self> {
        let (input, rx) = mpsc::sync_channel(1);
        let closed = Arc::new(AtomicBool::new(false));
        let reader = PtyReader {
            input: rx, closed: closed.clone(), started: false, pending: Vec::new(), sent: 0, answers: 0, shell: None,
        };
        Ok(Self { input, closed, reader: Some(reader) })
    }

    pub fn writer_clone(&self) -> PtyWriter {
        PtyWriter { input: self.input.clone(), pending: Vec::new() }
    }

    pub fn take_reader(&mut self) -> PtyReader { self.reader.take().unwrap() }
    pub fn child_exited(&self) -> bool { self.closed.load(Ordering::Acquire) }
    pub fn child_pid(&self) -> i32 { 0 }

    // A UART carries bytes only. Linux applications can use stty rows/cols.
    pub fn resize(&self, _cols: u16, _rows: u16) -> io::Result<()> { Ok(()) }
}

impl Drop for Pty {
    fn drop(&mut self) { self.closed.store(true, Ordering::Release); }
}

impl PtyWriter {
    pub fn send(&mut self, data: Vec<u8>) -> io::Result<()> {
        if self.pending.is_empty() {
            self.pending = data;
        } else {
            self.pending.extend_from_slice(&data);
        }
        self.flush_pending()
    }

    pub fn flush_pending(&mut self) -> io::Result<()> {
        if self.pending.is_empty() { return Ok(()); }
        match self.input.try_send(std::mem::take(&mut self.pending)) {
            Ok(()) => {}
            Err(TrySendError::Full(data)) => self.pending = data,
            Err(TrySendError::Disconnected(_)) => return Err(io::ErrorKind::BrokenPipe.into()),
        }
        Ok(())
    }
}

impl PtyReader {
    fn accept(&mut self, data: Vec<u8>) {
        self.pending = data;
        self.sent = 0;
        // Space for the UI's next batch, even when the guest has echo off.
        SignalToUI::set_ui_signal();
    }

    pub fn read(&mut self) -> Option<Vec<u8>> {
        if !self.started {
            if self.closed.load(Ordering::Acquire) || console(0, &mut []) < 0 { return None; }
            self.started = true;
        }
        if self.shell.is_some() { return self.read_shell(); }
        let mut buf = [0; 4096];
        while !self.closed.load(Ordering::Acquire) {
            if self.sent == self.pending.len() {
                if let Ok(data) = self.input.try_recv() { self.accept(data); }
            }
            if self.sent < self.pending.len() {
                let n = console(1, &mut self.pending[self.sent..]);
                if n >= 0 { self.sent += n as usize; }
            }
            match console(2, &mut buf) {
                -2 => {
                    if self.sent == self.pending.len() {
                        if let Ok(data) = self.input.recv_timeout(Duration::from_millis(1)) {
                            self.accept(data);
                        }
                    }
                }
                0 => {}
                n if n > 0 => {
                    self.answers = (self.answers + 1).min(2);
                    return Some(buf[..n as usize].to_vec());
                }
                _ if self.closed.load(Ordering::Acquire) => break,
                // The console closed right after its first message: it has no guest, and said why.
                _ if self.answers == 1 => return self.start_shell(),
                _ => break,
            }
        }
        self.closed.store(true, Ordering::Release);
        None
    }

    fn start_shell(&mut self) -> Option<Vec<u8>> {
        match NativeShell::start() {
            Ok((shell, hello)) => {
                self.shell = Some(shell);
                Some(hello.into_bytes())
            }
            Err(e) => {
                self.closed.store(true, Ordering::Release);
                Some(format!("Cannot start a shell ({e})\r\n").into_bytes())
            }
        }
    }

    fn read_shell(&mut self) -> Option<Vec<u8>> {
        let shell = self.shell.as_mut()?;
        while !self.closed.load(Ordering::Acquire) && !shell.exited() {
            if let Some(out) = shell.poll() { return Some(out.into_bytes()); }
            // Closing the terminal drops both senders, which ends an idle wait.
            let data = if shell.busy() {
                match self.input.recv_timeout(Duration::from_millis(4)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    data => data.ok(),
                }
            } else {
                self.input.recv().ok()
            };
            let Some(data) = data else { break };
            // Space for the UI's next batch.
            SignalToUI::set_ui_signal();
            let out = shell.input(&data);
            if !out.is_empty() { return Some(out.into_bytes()); }
        }
        self.closed.store(true, Ordering::Release);
        None
    }
}

impl Drop for PtyReader {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if self.started { console(3, &mut []); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The console's refusal is on the screen already; the shell takes over the same reader.
    #[test]
    fn a_machine_without_a_guest_gets_the_native_shell() {
        let mut pty = Pty::spawn(80, 24, None, None, &[], None).unwrap();
        let mut writer = pty.writer_clone();
        let mut reader = pty.take_reader();
        let hello = String::from_utf8(reader.start_shell().unwrap()).unwrap();
        assert!(hello.contains("MakepadOS shell"));
        writer.send(b"echo hi\rexit\r".to_vec()).unwrap();
        let mut shown = String::new();
        while let Some(bytes) = reader.read_shell() { shown.push_str(&String::from_utf8(bytes).unwrap()); }
        assert!(shown.contains("\r\nhi\r\n") && shown.ends_with("exit\r\n") && pty.child_exited(), "{shown:?}");
    }

    #[test]
    fn buffered_input_survives_backpressure_and_detects_close() {
        let mut pty = Pty::spawn(80, 24, None, None, &[], None).unwrap();
        let mut writer = pty.writer_clone();
        let reader = pty.take_reader();
        writer.send(vec![1]).unwrap();
        writer.send(vec![2]).unwrap();
        writer.send(vec![3]).unwrap();
        assert_eq!(reader.input.try_recv().unwrap(), [1]);
        writer.flush_pending().unwrap();
        assert_eq!(reader.input.try_recv().unwrap(), [2, 3]);
        drop(reader);
        assert!(pty.child_exited());
        assert_eq!(writer.send(vec![4]).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }
}
