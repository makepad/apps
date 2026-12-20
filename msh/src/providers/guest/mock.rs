//! A scripted guest in memory, for tests: it honours exec credit, records
//! what the host sent, and reports only what it is told to.

use super::transport::GuestVmTransport;
use makepad_agent_vm::{
    cow_workspace::Workspace,
    exec_client::{ExecEvent, ExecPort, ExecRequest},
    supervisor::{HostEvent, SendError, SpawnRequest},
};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

/// Bytes one mock output frame carries.
const CHUNK: usize = 4096;

/// What a mock program does.
#[derive(Clone, Default)]
pub struct MockRun {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// `None` keeps running until the transport is told otherwise.
    pub code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MockCall {
    Exec(ExecRequest),
    ExecSignal(i32),
    ExecDiscard,
    Spawn(SpawnRequest),
    Input(Vec<u8>),
    Resize(u16, u16),
    PtySignal(i32),
}

type Program = Box<dyn Fn(&ExecRequest) -> MockRun + Send>;

struct Exec {
    run: MockRun,
    sent: [usize; 2],
    credit: [usize; 2],
}

#[derive(Default)]
struct State {
    program: Option<Program>,
    workspace: Option<PathBuf>,
    execs: HashMap<u32, Exec>,
    exec_events: VecDeque<ExecEvent>,
    pty_events: VecDeque<HostEvent>,
    calls: Vec<MockCall>,
    next: u32,
    ptys: Vec<u32>,
    closed: bool,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl State {
    /// Sends what each port's credit allows, then the exit.
    fn pump(&mut self) {
        let mut done = Vec::new();
        for (&stream_id, exec) in &mut self.execs {
            loop {
                let mut moved = false;
                for port in [ExecPort::Stdout, ExecPort::Stderr] {
                    let i = port as usize;
                    let data = if i == 0 { &exec.run.stdout } else { &exec.run.stderr };
                    let n = (data.len() - exec.sent[i]).min(exec.credit[i]).min(CHUNK);
                    if n > 0 {
                        let data = data[exec.sent[i]..exec.sent[i] + n].to_vec();
                        self.exec_events.push_back(ExecEvent::Output { stream_id, port, data });
                        exec.sent[i] += n;
                        exec.credit[i] -= n;
                        moved = true;
                    }
                }
                if !moved {
                    break;
                }
            }
            if let Some(code) = exec.run.code {
                if exec.sent == [exec.run.stdout.len(), exec.run.stderr.len()] {
                    self.exec_events.push_back(ExecEvent::Exit { stream_id, code, signal: 0 });
                    done.push(stream_id);
                }
            }
        }
        for stream_id in done {
            self.execs.remove(&stream_id);
        }
    }
}

/// The test's side of a [`MockTransport`].
#[derive(Clone, Default)]
pub struct MockGuest(Arc<Mutex<State>>);

pub struct MockTransport {
    guest: MockGuest,
    workspace: Option<PathBuf>,
}

impl MockGuest {
    pub fn new(program: impl Fn(&ExecRequest) -> MockRun + Send + 'static) -> Self {
        let guest = Self::default();
        guest.state().program = Some(Box::new(program));
        guest
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn workspace(self, root: &Path) -> Self {
        self.state().workspace = Some(root.to_path_buf());
        self
    }

    /// The transport to attach, calling `wake` when the test reports events.
    pub fn transport(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Box<MockTransport> {
        let mut state = self.state();
        state.wake = Some(wake);
        Box::new(MockTransport { guest: self.clone(), workspace: state.workspace.clone() })
    }

    pub fn calls(&self) -> Vec<MockCall> {
        self.state().calls.clone()
    }

    fn report(&self, change: impl FnOnce(&mut State)) {
        let wake = {
            let mut state = self.state();
            change(&mut state);
            state.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Output on the latest terminal.
    pub fn pty_output(&self, data: &[u8]) {
        let data = data.to_vec();
        self.report(|s| {
            if let Some(&stream_id) = s.ptys.last() {
                s.pty_events.push_back(HostEvent::PtyOut { stream_id, data });
            }
        });
    }

    pub fn pty_exit(&self, code: i32) {
        self.report(|s| {
            if let Some(stream_id) = s.ptys.pop() {
                s.pty_events.push_back(HostEvent::Exit { stream_id, code, signal: 0 });
            }
        });
    }

    /// The transport drops with everything still running.
    pub fn disconnect(&self) {
        self.report(|s| {
            s.closed = true;
            let lost: Vec<u32> = s.execs.drain().map(|(id, _)| id).collect();
            s.exec_events.extend(lost.into_iter().map(|stream_id| ExecEvent::Unknown { stream_id }));
            s.pty_events.push_back(HostEvent::Closed { error: None });
        });
    }
}

impl MockTransport {
    fn call(&self, call: MockCall) -> Result<MutexGuard<'_, State>, SendError> {
        let mut state = self.guest.state();
        if state.closed {
            return Err(SendError::Closed);
        }
        state.calls.push(call);
        Ok(state)
    }
}

impl GuestVmTransport for MockTransport {
    fn connected(&self) -> bool {
        !self.guest.state().closed
    }

    fn host_workspace(&self) -> Option<&Path> {
        self.workspace.as_deref()
    }

    fn aios_bridge_attached(&self) -> bool {
        false
    }

    fn review(&self) -> Option<Arc<Workspace>> {
        None
    }

    fn open_exec(&mut self, request: &ExecRequest) -> Result<u32, SendError> {
        let mut state = self.call(MockCall::Exec(request.clone()))?;
        state.next += 1;
        let stream_id = state.next;
        let run = state.program.as_ref().map(|p| p(request)).unwrap_or_default();
        let credit = [request.stdout_credit as usize, request.stderr_credit as usize];
        state.execs.insert(stream_id, Exec { run, sent: [0; 2], credit });
        state.exec_events.push_back(ExecEvent::Started { stream_id });
        state.pump();
        Ok(stream_id)
    }

    fn exec_event(&mut self) -> Option<ExecEvent> {
        self.guest.state().exec_events.pop_front()
    }

    fn exec_credit(&mut self, stream_id: u32, port: ExecPort, bytes: u32) -> Result<(), SendError> {
        let mut state = self.guest.state();
        if let Some(exec) = state.execs.get_mut(&stream_id) {
            exec.credit[port as usize] += bytes as usize;
        }
        state.pump();
        Ok(())
    }

    fn exec_signal(&mut self, _stream_id: u32, signum: i32) -> Result<(), SendError> {
        self.call(MockCall::ExecSignal(signum)).map(drop)
    }

    fn exec_discard(&mut self, stream_id: u32) -> Result<(), SendError> {
        let mut state = self.call(MockCall::ExecDiscard)?;
        // As a real session does, the program's end is still reported.
        if state.execs.remove(&stream_id).is_some() {
            state.exec_events.push_back(ExecEvent::Exit { stream_id, code: 0, signal: 2 });
        }
        Ok(())
    }

    fn spawn_pty(&mut self, stream_id: u32, request: &SpawnRequest) -> Result<(), SendError> {
        self.call(MockCall::Spawn(request.clone()))?.ptys.push(stream_id);
        Ok(())
    }

    fn pty_event(&mut self) -> Option<HostEvent> {
        self.guest.state().pty_events.pop_front()
    }

    fn pty_input(&mut self, _stream_id: u32, data: &[u8]) -> Result<(), SendError> {
        self.call(MockCall::Input(data.to_vec())).map(drop)
    }

    fn pty_resize(&mut self, _stream_id: u32, cols: u16, rows: u16) -> Result<(), SendError> {
        self.call(MockCall::Resize(cols, rows)).map(drop)
    }

    fn pty_signal(&mut self, _stream_id: u32, signum: i32) -> Result<(), SendError> {
        self.call(MockCall::PtySignal(signum)).map(drop)
    }
}
