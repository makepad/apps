//! Guest stdout as a file msh can read.
//!
//! msh's pipelines pull bytes from its filesystem provider, so a running exec
//! is one more file there: [`PipeFs`] serves it, and [`PipeReader`] pulls it
//! from the VM thread, returning credit as the pipeline uses the bytes. A
//! stage that has had enough drops the reader, which interrupts the program.

use super::{exit_status, GuestVmProvider, PipeEvent, VmMsg};
use makepad_agent_vm::exec_client::ExecPort;
use makepad_file_trash::{TrashEntry, TrashReceipt};
use makepad_msh_core::{
    CancelToken, EntryV1, FsErr, FsProvider, PathRef, ProcessV1, ProviderCaps, ProviderId, ReplaceWriter,
};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, mpsc::Receiver, Arc, Mutex, MutexGuard},
};

/// How a piped exec ended, as far as its reader saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    /// The reader stopped first.
    #[default]
    Open,
    Status(i32),
    Refused(String),
    Lost,
    Interrupted,
}

/// What the pipeline's owner learns once the reader is gone.
pub type SharedEnding = Arc<Mutex<Ending>>;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct PipeReader {
    pub provider: GuestVmProvider,
    pub stream_id: u32,
    pub events: Receiver<PipeEvent>,
    pub cancel: CancelToken,
    pub ending: SharedEnding,
    /// Sees each chunk as it arrives: the port and its bytes.
    pub tee: Box<dyn FnMut(ExecPort, &[u8]) + Send>,
    pub pending: Vec<u8>,
    pub taken: usize,
}

impl PipeReader {
    fn end(&self, ending: Ending) {
        *lock(&self.ending) = ending;
    }

    fn credit(&self, port: ExecPort, bytes: usize) {
        let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
        self.provider.send(VmMsg::Credit { stream_id: self.stream_id, port, bytes });
    }
}

impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.cancel.cancelled() {
                self.end(Ending::Interrupted);
                return Err(io::Error::other("interrupted"));
            }
            if self.taken < self.pending.len() {
                let n = out.len().min(self.pending.len() - self.taken);
                out[..n].copy_from_slice(&self.pending[self.taken..self.taken + n]);
                self.taken += n;
                if self.taken == self.pending.len() {
                    self.credit(ExecPort::Stdout, self.taken);
                }
                return Ok(n);
            }
            match &*lock(&self.ending) {
                Ending::Status(_) => return Ok(0),
                Ending::Open => {}
                _ => return Err(io::Error::other("the guest program's output is gone")),
            }
            match self.events.recv() {
                Ok(PipeEvent::Out(data)) => {
                    (self.tee)(ExecPort::Stdout, &data);
                    (self.pending, self.taken) = (data, 0);
                }
                Ok(PipeEvent::Err(data)) => {
                    (self.tee)(ExecPort::Stderr, &data);
                    self.credit(ExecPort::Stderr, data.len());
                }
                Ok(PipeEvent::Exit { code, signal }) => self.end(Ending::Status(exit_status(code, signal))),
                Ok(PipeEvent::Refused(reason)) => {
                    self.end(Ending::Refused(reason.clone()));
                    return Err(io::Error::other(reason));
                }
                Ok(PipeEvent::Interrupted) => {
                    self.end(Ending::Interrupted);
                    return Err(io::Error::other("interrupted"));
                }
                Ok(PipeEvent::Lost) | Err(_) => {
                    self.end(Ending::Lost);
                    return Err(io::Error::other("Unknown (VM disconnected)"));
                }
            }
        }
    }
}

impl Drop for PipeReader {
    fn drop(&mut self) {
        if *lock(&self.ending) == Ending::Open {
            self.provider.send(VmMsg::Close { stream_id: self.stream_id });
        }
    }
}

/// Where guest pipes appear to msh. Nothing is there on any disk.
const PIPES: &str = "/.msh-vm";

type Pipes = Mutex<HashMap<PathBuf, Box<dyn Read + Send>>>;

/// The shell's filesystem with the running guest pipes in it.
pub struct PipeFs {
    inner: Arc<dyn FsProvider>,
    pipes: Pipes,
}

impl PipeFs {
    pub fn new(inner: Arc<dyn FsProvider>) -> Self {
        Self { inner, pipes: Pipes::default() }
    }

    /// The name the next pipe of `stream_id` is opened under, once.
    pub fn name(stream_id: u32) -> String {
        format!("{PIPES}/{stream_id}")
    }

    pub fn offer(&self, stream_id: u32, pipe: Box<dyn Read + Send>) {
        lock(&self.pipes).insert(PathBuf::from(Self::name(stream_id)), pipe);
    }

    /// Drops a pipe the pipeline never opened.
    pub fn withdraw(&self, stream_id: u32) {
        let pipe = lock(&self.pipes).remove(Path::new(&Self::name(stream_id)));
        drop(pipe);
    }
}

impl FsProvider for PipeFs {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }
    fn label(&self) -> &str {
        self.inner.label()
    }
    fn mount_epoch(&self) -> u64 {
        self.inner.mount_epoch()
    }
    fn capabilities(&self, path: &Path) -> ProviderCaps {
        self.inner.capabilities(path)
    }
    fn same_file(&self, a: &Path, b: &Path) -> bool {
        self.inner.same_file(a, b)
    }
    fn is_protected_vault(&self, path: &Path) -> bool {
        self.inner.is_protected_vault(path)
    }
    fn path_ref(&self, path: &Path) -> Result<PathRef, FsErr> {
        self.inner.path_ref(path)
    }
    fn validate(&self, item: &PathRef, write: bool) -> Result<(), FsErr> {
        self.inner.validate(item, write)
    }
    fn list_dir(&self, path: &Path, need_meta: bool, cancel: &AtomicBool) -> Result<Vec<EntryV1>, FsErr> {
        self.inner.list_dir(path, need_meta, cancel)
    }
    fn stat(&self, path: &Path) -> Result<EntryV1, FsErr> {
        self.inner.stat(path)
    }
    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsErr> {
        if path.starts_with(PIPES) {
            return lock(&self.pipes).remove(path).ok_or_else(|| FsErr::NotFound(path.into()));
        }
        self.inner.open_read(path)
    }
    fn open_write_exclusive(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsErr> {
        self.inner.open_write_exclusive(path)
    }
    fn open_append(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsErr> {
        self.inner.open_append(path)
    }
    fn open_replace(&self, path: &Path) -> Result<Box<dyn ReplaceWriter>, FsErr> {
        self.inner.open_replace(path)
    }
    fn rename_noreplace(&self, src: &Path, dst: &Path) -> Result<(), FsErr> {
        self.inner.rename_noreplace(src, dst)
    }
    fn mkdir(&self, path: &Path, parents: bool) -> Result<(), FsErr> {
        self.inner.mkdir(path, parents)
    }
    fn touch(&self, path: &Path) -> Result<(), FsErr> {
        self.inner.touch(path)
    }
    fn trash(&self, path: &Path) -> Result<TrashReceipt, FsErr> {
        self.inner.trash(path)
    }
    fn trash_list(&self) -> Result<Vec<TrashEntry>, FsErr> {
        self.inner.trash_list()
    }
    fn trash_restore(&self, id: &str) -> Result<PathBuf, FsErr> {
        self.inner.trash_restore(id)
    }
    fn trash_empty(&self, ids: &[String], cancel: &AtomicBool) -> Result<(), FsErr> {
        self.inner.trash_empty(ids, cancel)
    }
    fn remove_permanent(&self, path: &Path, recursive: bool) -> Result<(), FsErr> {
        self.inner.remove_permanent(path, recursive)
    }
    fn list_processes(&self) -> Result<Vec<ProcessV1>, FsErr> {
        self.inner.list_processes()
    }
    fn signal_process(&self, pid: u32, sig: i32) -> Result<(), FsErr> {
        self.inner.signal_process(pid, sig)
    }
}
