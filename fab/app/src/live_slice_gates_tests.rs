    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::Mutex;

    /// An armed place: where, who hears the arrival, and the release the thread waits for.
    type Gate = (&'static str, Sender<()>, Receiver<()>);

    static ARMED: Mutex<Vec<Gate>> = Mutex::new(Vec::new());

    thread_local! {
        static MARKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The next marked thread to reach `at` stops there: the first receiver hears it come, the
    /// sender lets it on (dropping it does too).
    pub(crate) fn arm(at: &'static str) -> (Receiver<()>, Sender<()>) {
        let (came, arrived) = channel();
        let (go, wait) = channel();
        ARMED.lock().unwrap().push((at, came, wait));
        (arrived, go)
    }

    /// Take `at` down if no thread reached it: its receiver then ends at once (a thread that
    /// finished or panicked without coming there), instead of waiting for an arrival.
    pub(crate) fn disarm(at: &'static str) {
        ARMED.lock().unwrap().retain(|g| g.0 != at);
    }

    /// This thread stops at the armed places (no other thread does).
    pub(crate) fn mark() {
        MARKED.with(|m| m.set(true));
    }

    /// A thread at `at`: it waits there when it is marked and a test armed the place.
    pub(crate) fn reach(at: &'static str) {
        if !MARKED.with(std::cell::Cell::get) {
            return;
        }
        let gate = {
            let mut armed = ARMED.lock().unwrap();
            armed.iter().position(|g| g.0 == at).map(|k| armed.remove(k))
        };
        if let Some((_, came, wait)) = gate {
            let _ = came.send(());
            let _ = wait.recv();
        }
    }

    /// The hub engine's polls a test holds ([`pace_runs`]): each waits here as a job, on no thread.
    static PACED: Mutex<Option<Vec<super::PendingJob>>> = Mutex::new(None);

    /// The hub engine's runs wait after their first poll (each part's viewed layers, which it sends
    /// first) until the guard lets them on: the observer ([`super::OBSERVE`]) hears "run held".
    pub(crate) fn pace_runs() -> Paced {
        *PACED.lock().unwrap() = Some(Vec::new());
        Paced(())
    }

    /// Dropped, it lets the held polls on and holds no more.
    pub(crate) struct Paced(());

    impl Drop for Paced {
        fn drop(&mut self) {
            let held = PACED.lock().unwrap().take().unwrap_or_default();
            for job in held {
                super::submit(job, true);
            }
        }
    }

    /// A poll of the hub engine's run: held while a test paces the runs, else back to be submitted.
    pub(super) fn pace(job: super::PendingJob) -> Option<super::PendingJob> {
        let first = {
            let mut paced = PACED.lock().unwrap();
            let Some(held) = paced.as_mut() else { return Some(job) };
            held.push(job);
            held.len() == 1
        };
        if first {
            if let Some(tx) = super::OBSERVE.lock().unwrap().as_ref() {
                let _ = tx.send((std::time::Instant::now(), "run held".into(), None, None));
            }
        }
        None
    }

    /// The live state's owner is idle with nothing unpublished, and a view took its newest
    /// publication: every publication of what it applied is out and taken.
    pub(crate) fn publications_taken() -> bool {
        let owner = &super::hub().owner;
        let _depth = super::shot_depth::enter();
        let inbox = owner.inbox.lock().unwrap();
        let idle = inbox.state.as_ref().is_some_and(|l| l.unpublished == super::Unpublished::default());
        idle && inbox.msgs.is_empty() && !inbox.submitted && owner.taken.load(std::sync::atomic::Ordering::Acquire)
    }
