//! The shell of a MakepadOS terminal whose machine has no Linux guest to run: msh's commands on
//! the files this app may reach, as lines of text. The PTY reader thread edits the line and never
//! waits on a command, so Ctrl-C and closing the window reach one that is still running.
use makepad_msh_core::{formats, Block, CancelToken, HostRequest, LocalFsProvider, MshValue, Session};
use makepad_msh_splash::SplashEngine;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;

const CLEAR: &str = "\x1b[H\x1b[2J";

/// Where in an escape sequence the input is.
#[derive(Clone, Copy, PartialEq)]
enum Escape { None, Start, Sequence }

pub struct NativeShell {
    commands: SyncSender<(String, CancelToken)>,
    /// What a command printed and the prompt after it.
    results: Receiver<(String, String)>,
    prompt: String,
    line: Vec<u8>,
    escape: Escape,
    history: Vec<Vec<u8>>,
    /// The history entry on the line, `history.len()` for a line of its own.
    at: usize,
    running: Option<CancelToken>,
    /// Typed while a command runs.
    ahead: Vec<u8>,
    exited: bool,
}

impl NativeShell {
    /// The shell and what it prints first.
    pub fn start() -> io::Result<(Self, String)> {
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/home"), PathBuf::from);
        let start = std::env::current_dir().ok().filter(|d| d.parent().is_some()).unwrap_or_else(|| home.clone());
        let (commands, inbox) = mpsc::sync_channel::<(String, CancelToken)>(1);
        let (outbox, results) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("terminal-msh".into()).spawn(move || {
            // A session stays on the thread that made it.
            let mut session = Session::new(Arc::new(LocalFsProvider::new()), start).with_splash(Arc::new(SplashEngine::new()));
            session.set_home(home.clone());
            if outbox.send((String::new(), prompt(&session, &home))).is_err() { return; }
            while let Ok((source, cancel)) = inbox.recv() {
                let text = match session.submit(&source, &cancel) {
                    Ok(blocks) => blocks.iter().map(|b| block_text(b)).collect(),
                    Err(e) => format!("msh: {}\n", e.message),
                };
                // A background run goes on only while someone drives it.
                for id in session.job_ids().collect::<Vec<_>>() {
                    while session.advance(id) {}
                }
                if outbox.send((text, prompt(&session, &home))).is_err() { return; }
            }
        })?;
        let (_, prompt) = results.recv().map_err(|_| io::Error::other("msh stopped"))?;
        let shell = Self {
            commands, results, prompt, line: Vec::new(), escape: Escape::None, history: Vec::new(), at: 0,
            running: None, ahead: Vec::new(), exited: false,
        };
        let hello = format!("Running the MakepadOS shell instead. `help` lists its commands, `exit` leaves.\r\n{}", shell.prompt);
        Ok((shell, hello))
    }

    pub fn exited(&self) -> bool { self.exited }

    /// A command is running.
    pub fn busy(&self) -> bool { self.running.is_some() }

    /// Takes typed bytes and returns what the terminal shows for them.
    pub fn input(&mut self, bytes: &[u8]) -> String {
        let mut out = String::new();
        let mut from = 0;
        while from < bytes.len() && !self.exited {
            let byte = bytes[from];
            from += 1;
            if let Some(cancel) = &self.running {
                if byte == 3 {
                    cancel.cancel();
                    self.ahead.clear();
                    out.push_str("^C\r\n");
                } else {
                    self.ahead.push(byte);
                }
                continue;
            }
            self.key(byte, &mut out);
        }
        out
    }

    /// The output of a command that has ended since, then what was typed ahead.
    pub fn poll(&mut self) -> Option<String> {
        self.running.as_ref()?;
        let (text, prompt) = match self.results.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.exited = true;
                return Some("msh stopped\r\n".into());
            }
        };
        self.running = None;
        self.prompt = prompt;
        let mut out = text.replace('\n', "\r\n");
        if !out.is_empty() && !out.ends_with("\r\n") && !out.ends_with(CLEAR) { out.push_str("\r\n"); }
        out.push_str(&self.prompt);
        let ahead = std::mem::take(&mut self.ahead);
        out.push_str(&self.input(&ahead));
        Some(out)
    }

    fn key(&mut self, byte: u8, out: &mut String) {
        match (self.escape, byte) {
            (Escape::Start, b'[' | b'O') => { self.escape = Escape::Sequence; return; }
            (Escape::Start, _) => { self.escape = Escape::None; return; }
            (Escape::Sequence, 0x40..=0x7e) => {
                self.escape = Escape::None;
                match byte {
                    b'A' if self.at > 0 => self.recall(self.at - 1, out),
                    b'B' if self.at < self.history.len() => self.recall(self.at + 1, out),
                    _ => {}
                }
                return;
            }
            (Escape::Sequence, _) => return,
            (Escape::None, _) => {}
        }
        match byte {
            0x1b => self.escape = Escape::Start,
            b'\r' | b'\n' => {
                out.push_str("\r\n");
                self.enter(out);
            }
            3 => {
                self.line.clear();
                self.at = self.history.len();
                out.push_str("^C\r\n");
                out.push_str(&self.prompt);
            }
            4 if self.line.is_empty() => self.exited = true,
            8 | 0x7f => {
                // A character's continuation bytes go with its first.
                while self.line.pop().is_some_and(|b| b & 0xc0 == 0x80) {}
                self.redraw(out);
            }
            12 => {
                out.push_str(CLEAR);
                self.redraw(out);
            }
            21 => {
                self.line.clear();
                self.redraw(out);
            }
            0..=0x1f => {}
            _ => {
                self.line.push(byte);
                // Show a character once all of its bytes are here.
                let start = self.line.iter().rposition(|b| b & 0xc0 != 0x80).unwrap_or(0);
                if let Ok(s) = std::str::from_utf8(&self.line[start..]) { out.push_str(s); }
            }
        }
    }

    fn enter(&mut self, out: &mut String) {
        let line = std::mem::take(&mut self.line);
        let source = String::from_utf8_lossy(&line).trim().to_owned();
        if source == "exit" {
            self.exited = true;
            return;
        }
        if !source.is_empty() {
            if self.history.last() != Some(&line) { self.history.push(line); }
            let cancel = CancelToken::new();
            if self.commands.try_send((source, cancel.clone())).is_ok() {
                self.running = Some(cancel);
            } else {
                self.exited = true;
            }
        } else {
            out.push_str(&self.prompt);
        }
        self.at = self.history.len();
    }

    fn recall(&mut self, at: usize, out: &mut String) {
        self.at = at;
        self.line = self.history.get(at).cloned().unwrap_or_default();
        self.redraw(out);
    }

    fn redraw(&self, out: &mut String) {
        out.push_str("\r\x1b[K");
        out.push_str(&self.prompt);
        out.push_str(&String::from_utf8_lossy(&self.line));
    }
}

impl Drop for NativeShell {
    fn drop(&mut self) {
        if let Some(cancel) = &self.running { cancel.cancel(); }
    }
}

fn prompt(session: &Session, home: &std::path::Path) -> String {
    let cwd = match session.cwd().strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => session.cwd().display().to_string(),
    };
    format!("\x1b[1;34m{cwd}\x1b[0m $ ")
}

fn block_text(block: &Block) -> String {
    let mut out = match block.value() {
        Ok(MshValue::Unit) => String::new(),
        Ok(MshValue::Bytes(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
        Ok(value) => {
            let text = formats::to("text", &value).map_or_else(|e| e, |b| String::from_utf8_lossy(&b).into_owned());
            if matches!(value, MshValue::Table(_)) { columns(&text) } else { text }
        }
        Err(e) => e,
    };
    if !block.err.is_empty() {
        if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); }
        out.push_str("\x1b[31m");
        out.push_str(block.err.trim_end());
        out.push_str("\x1b[0m\n");
    }
    for request in &block.requests {
        match request {
            HostRequest::Cwd(_) => {}
            HostRequest::Clear => out.push_str(CLEAR),
            HostRequest::Open(path) | HostRequest::Reveal(path) =>
                out.push_str(&format!("{}: open it from Files or the msh app\n", path.path.display())),
        }
    }
    out
}

/// Pads the tab separated fields of `text` to columns.
fn columns(text: &str) -> String {
    let mut widths = Vec::new();
    for line in text.lines() {
        for (i, field) in line.split('\t').enumerate() {
            if i == widths.len() { widths.push(0); }
            widths[i] = widths[i].max(field.chars().count());
        }
    }
    let mut out = String::with_capacity(text.len() * 2);
    for line in text.lines() {
        let start = out.len();
        for (field, width) in line.split('\t').zip(&widths) { out.push_str(&format!("{field:width$}  ")); }
        out.truncate(start + out[start..].trim_end().len());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait(shell: &mut NativeShell) -> String {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(out) = shell.poll() { return out; }
            assert!(Instant::now() < end, "the command never ended");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn lines_run_as_msh_commands_and_typing_ahead_keeps_its_order() {
        let (mut shell, hello) = NativeShell::start().unwrap();
        assert!(hello.ends_with("$ "));
        // An edited line, with a two byte character erased whole.
        assert_eq!(shell.input("echo é".as_bytes()), "echo é");
        assert!(shell.input(&[0x7f]).ends_with("$ echo "));
        assert_eq!(shell.input(b"one\recho two\r"), "one\r\n");
        let out = wait(&mut shell);
        assert!(out.starts_with("one\r\n") && out.ends_with("echo two\r\n"), "{out:?}");
        assert!(wait(&mut shell).starts_with("two\r\n"));
        // Up twice, then down past the newest.
        assert!(shell.input(b"\x1b[A\x1b[A").ends_with("$ echo one"));
        assert!(shell.input(b"\x1b[B\x1b[B").ends_with("$ "));
        shell.input(b"no-such-command\r");
        assert!(wait(&mut shell).starts_with("msh: "));
        shell.input(b"exit\r");
        assert!(shell.exited());
    }

    #[test]
    fn tables_line_up() {
        assert_eq!(columns("name\tsize\na\t10\nlonger\t2\n"), "name    size\na       10\nlonger  2\n");
    }
}
