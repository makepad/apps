//! What the shell needs from a running Linux VM, and the landed
//! [`HostSession`] as that.

use makepad_agent_vm::{
    cow_workspace::Workspace,
    exec_client::{ExecEvent, ExecPort, ExecRequest},
    supervisor::{HostEvent, HostSession, SendError, SpawnRequest},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// One attached guest. Every method is non-blocking; the transport calls the
/// provider's waker when an event is ready.
pub trait GuestVmTransport: Send {
    fn connected(&self) -> bool;
    /// The host directory the guest has at `/workspace`, if the session knows.
    fn host_workspace(&self) -> Option<&Path>;
    fn aios_bridge_attached(&self) -> bool;
    /// The copy-on-write workspace whose changes `vm diff` reports.
    fn review(&self) -> Option<Arc<Workspace>>;

    fn open_exec(&mut self, request: &ExecRequest) -> Result<u32, SendError>;
    fn exec_event(&mut self) -> Option<ExecEvent>;
    fn exec_credit(&mut self, stream_id: u32, port: ExecPort, bytes: u32) -> Result<(), SendError>;
    fn exec_signal(&mut self, stream_id: u32, signum: i32) -> Result<(), SendError>;
    fn exec_discard(&mut self, stream_id: u32) -> Result<(), SendError>;

    fn spawn_pty(&mut self, stream_id: u32, request: &SpawnRequest) -> Result<(), SendError>;
    fn pty_event(&mut self) -> Option<HostEvent>;
    fn pty_input(&mut self, stream_id: u32, data: &[u8]) -> Result<(), SendError>;
    fn pty_resize(&mut self, stream_id: u32, cols: u16, rows: u16) -> Result<(), SendError>;
    fn pty_signal(&mut self, stream_id: u32, signum: i32) -> Result<(), SendError>;
}

/// A started [`HostSession`]. Start it with the provider's waker.
pub struct HostSessionTransport {
    pub session: HostSession,
    pub host_workspace: Option<PathBuf>,
    pub review: Option<Arc<Workspace>>,
    pub aios: bool,
}

impl GuestVmTransport for HostSessionTransport {
    fn connected(&self) -> bool {
        !self.session.is_closed()
    }

    fn host_workspace(&self) -> Option<&Path> {
        self.host_workspace.as_deref()
    }

    fn aios_bridge_attached(&self) -> bool {
        self.aios
    }

    fn review(&self) -> Option<Arc<Workspace>> {
        self.review.clone()
    }

    fn open_exec(&mut self, request: &ExecRequest) -> Result<u32, SendError> {
        self.session.open_exec(request)
    }

    fn exec_event(&mut self) -> Option<ExecEvent> {
        self.session.try_exec_event()
    }

    fn exec_credit(&mut self, stream_id: u32, port: ExecPort, bytes: u32) -> Result<(), SendError> {
        self.session.send_exec_credit(stream_id, port, bytes)
    }

    fn exec_signal(&mut self, stream_id: u32, signum: i32) -> Result<(), SendError> {
        self.session.signal_exec(stream_id, signum)
    }

    fn exec_discard(&mut self, stream_id: u32) -> Result<(), SendError> {
        self.session.discard_exec(stream_id)
    }

    fn spawn_pty(&mut self, stream_id: u32, request: &SpawnRequest) -> Result<(), SendError> {
        self.session.spawn_agent(stream_id, request)
    }

    fn pty_event(&mut self) -> Option<HostEvent> {
        self.session.try_event()
    }

    fn pty_input(&mut self, stream_id: u32, data: &[u8]) -> Result<(), SendError> {
        self.session.pty_input(stream_id, data)
    }

    fn pty_resize(&mut self, stream_id: u32, cols: u16, rows: u16) -> Result<(), SendError> {
        self.session.resize(stream_id, cols, rows)
    }

    fn pty_signal(&mut self, stream_id: u32, signum: i32) -> Result<(), SendError> {
        self.session.signal(stream_id, signum)
    }
}
