//! Ordered background work. The UI holds overflow and dispatches again when
//! a completion arrives. A slow size walk never blocks directory navigation.
use super::FilesView;
use makepad_widgets::{Cx, makepad_platform::thread::{SignalToUI, ThreadOptions}};
use std::{collections::VecDeque, sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError}};

type Apply = Box<dyn FnOnce(&mut FilesView, &mut Cx) + Send>;
type Job = Box<dyn FnOnce() -> Completion + Send>;
struct Completion(Apply);

impl std::fmt::Debug for Completion {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Retired file listing")
    }
}

#[derive(Default)]
pub(super) struct Jobs {
    worker: Option<(SyncSender<Job>, Receiver<Completion>)>,
    pending: VecDeque<Job>,
}

impl Jobs {
    pub fn run<T: Send + 'static>(
        &mut self,
        cx: &mut Cx,
        work: impl FnOnce() -> T + Send + 'static,
        apply: impl FnOnce(&mut FilesView, &mut Cx, T) + Send + 'static,
    ) {
        if self.worker.is_none() {
            let (tx, rx) = sync_channel::<Job>(1);
            let (send, results) = sync_channel(1);
            let options = ThreadOptions { name: Some("files".into()), ..Default::default() };
            match cx.thread_spawner().spawn_worker(options, move || {
                while let Ok(job) = rx.recv() {
                    if let Err(retired) = send.send(job()) {
                        Cx::post_action(retired.0);
                        break;
                    }
                    SignalToUI::set_ui_signal();
                }
            }) {
                Ok(worker) => worker.detach(),
                Err(error) => {
                    makepad_widgets::error!("Files worker unavailable: {error:?}");
                    return;
                }
            }
            self.worker = Some((tx, results));
        }
        self.pending.push_back(Box::new(move || {
            let result = work();
            Completion(Box::new(move |view, cx| apply(view, cx, result)))
        }));
        self.dispatch();
    }

    fn dispatch(&mut self) {
        let Some((tx, _)) = &self.worker else { return };
        while let Some(job) = self.pending.pop_front() {
            match tx.try_send(job) {
                Ok(()) => {}
                Err(TrySendError::Full(job)) => {
                    self.pending.push_front(job);
                    break;
                }
                Err(TrySendError::Disconnected(job)) => {
                    self.pending.push_front(job);
                    self.worker = None;
                    makepad_widgets::error!("Files worker stopped");
                    break;
                }
            }
        }
    }

    pub fn next(&mut self) -> Option<Apply> {
        let result = self.worker.as_ref()?.1.try_recv().ok()?;
        self.dispatch();
        Some(result.0)
    }
}
