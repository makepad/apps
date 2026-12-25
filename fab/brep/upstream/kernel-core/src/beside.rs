//! Work items worked out on worker threads beside each other (not upstream).
//!
//! A query that does the same work for each of many entities (a face's tight box, a trim
//! piece's integral) can work the items out on worker threads and then take their answers
//! one after another, in item order, as it would have worked them out itself. Each worker
//! has a kernel of its own ([`Kernel::worker_view`]: the caller's tolerances, options,
//! cancel token and shared memos), and each item's work is counted apart
//! ([`Kernel::work_counters`]), so the caller adds to its own counts the work of exactly
//! the items it takes ([`crate::kernel::WorkCounters::add_counted`]).
//!
//! The workers are [`solidcore_par`]'s: the application's own where it installs a pool there,
//! else threads started for the call.

use crate::kernel::{Counted, Kernel};

/// The most threads one call shares its items over: keeps desktop cores busy up to 32 threads
/// while avoiding the cross-socket contention that slows down calls and multiplies CPU time on
/// many-core servers (64-152+ threads).
const MOST_WORKERS: usize = 32;

std::thread_local! {
    /// Whether this thread is one of [`work_beside`]'s workers.
    static A_WORKER: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// Whether the item this thread works out is one of a [`work_beside_nesting`] call's,
    /// whose own items [`work_beside_within`] shares out once more.
    static NESTING_ITEM: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// The calling thread's [`NESTING_ITEM`] set while it works out items, and put back as it
/// was (`.0`) when dropped, also by a panic.
struct NestingItem(bool);

impl NestingItem {
    /// The calling thread's mark set to `nesting` until dropped.
    fn enter(nesting: bool) -> Self {
        Self(NESTING_ITEM.with(|n| n.replace(nesting)))
    }
}

impl Drop for NestingItem {
    fn drop(&mut self) {
        NESTING_ITEM.with(|n| n.set(self.0));
    }
}

/// Whether the calling thread works out an item of a [`work_beside_nesting`] call (a body's
/// face), whose own items (its trim pieces) may be shared out in turn.
fn nesting_item() -> bool {
    NESTING_ITEM.with(core::cell::Cell::get)
}

/// How many threads a call shares its items over when the machine offers `available`: every
/// core up to [`MOST_WORKERS`].
const fn workers_for(available: usize) -> usize {
    if available < MOST_WORKERS {
        available
    } else {
        MOST_WORKERS
    }
}

/// The items a round-at-a-time caller hands over at once when the machine offers `available`:
/// one for each thread a call shares them over, at least 8 and at most [`MOST_WORKERS`].
const fn one_round_for(available: usize) -> usize {
    let workers = workers_for(available);
    if workers < 8 {
        8
    } else {
        workers
    }
}

/// The threads a call may share its items over ([`solidcore_par::threads`] capped at
/// [`MOST_WORKERS`]: the installed pool's, else the cores on the desktop, else 1). A call's answers are taken in item
/// order whatever the threads, so how many work them out changes only how soon they are ready
/// (a G^n section certificate's spans worked out ahead, a body's trim pieces' integrals).
fn cores() -> usize {
    workers_for(solidcore_par::threads())
}

/// The items a caller that works its items out a round at a time hands over at once: one for
/// each thread a call shares them over, at least 8 and at
/// most [`MOST_WORKERS`].
pub(crate) fn one_round() -> usize {
    one_round_for(solidcore_par::threads())
}

/// Whether [`work_beside`] works nothing out beside each other for `k`, whatever the items:
/// with fewer than 2 threads (the browser build without its worker pool); for a cancel token whose polls are counted
/// or observed ([`crate::kernel::CancelToken::counts_polls`]: polls on several threads would
/// count in another order); or on one of its own workers (their items already beside each
/// other: a face's trim pieces within the faces). A caller asks first, before listing its
/// items, so that listing is not done for nothing.
pub(crate) fn declines(k: &Kernel) -> bool {
    cores() < 2
        || A_WORKER.with(core::cell::Cell::get)
        || k.cancel
            .as_ref()
            .is_some_and(crate::kernel::CancelToken::counts_polls)
}

/// The workers taken by one call ([`PoolHeld::take`]) until dropped, also by a panic.
struct PoolHeld;

static POOL_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl PoolHeld {
    /// The workers, where no other call holds it.
    fn take() -> Option<Self> {
        use std::sync::atomic::Ordering;
        POOL_BUSY
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| PoolHeld)
    }
}

impl Drop for PoolHeld {
    fn drop(&mut self) {
        POOL_BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// The calling thread marked as one of [`work_beside`]'s workers while it takes items, and
/// put back as it was (`.0`) when dropped, also by a panic.
struct MarkedWorker(bool);

impl Drop for MarkedWorker {
    fn drop(&mut self) {
        A_WORKER.with(|w| w.set(self.0));
    }
}

/// One worker's share of a call: the next item not yet taken, until none is left, each
/// answer kept with the work it counted on `wk`.
fn take_items<T>(
    wk: &Kernel,
    next: &std::sync::atomic::AtomicUsize,
    made: &[std::sync::Mutex<Option<(T, Counted)>>],
    work: &(impl Fn(&Kernel, usize) -> T + Sync),
) {
    loop {
        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(slot) = made.get(i) else { break };
        let answer = work(wk, i);
        let counted = wk.work_counters.take_counted();
        *slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((answer, counted));
    }
}

/// `work(kernel, i)` for every `i` in `0..n`, on threads beside each other: each item's
/// answer with the work it counted, in item order. Up to `cores()` copies ([`on_copies`], one
/// of them the caller's) each take the next item not yet taken until none is left, each on a
/// kernel of its own made from `k` ([`Kernel::worker_view`]) whose counts start empty for
/// each item.
///
/// `None` where the items are not worked out beside each other, and the caller works them
/// out itself: where it [`declines`], for fewer than 2 items, while another thread's call
/// holds the workers, or where an item panics.
pub(crate) fn work_beside<T: Send>(
    k: &Kernel,
    n: usize,
    work: impl Fn(&Kernel, usize) -> T + Sync,
) -> Option<Vec<(T, Counted)>> {
    share(k, n, &work, false)
}

/// [`work_beside`] whose items may share items of their own out once more
/// ([`work_beside_within`]: a body's faces, each with its trim pieces), taken by the workers
/// that have no item of this call left. Answers and counts as [`work_beside`]'s.
pub(crate) fn work_beside_nesting<T: Send>(
    k: &Kernel,
    n: usize,
    work: impl Fn(&Kernel, usize) -> T + Sync,
) -> Option<Vec<(T, Counted)>> {
    share(k, n, &work, true)
}

/// [`declines`] for a call made by an item that may be one of a [`work_beside_nesting`]
/// call's: such an item's items are not declined for its being on a worker.
pub(crate) fn declines_within(k: &Kernel) -> bool {
    if nesting_item() {
        cores() < 2
            || k.cancel
                .as_ref()
                .is_some_and(crate::kernel::CancelToken::counts_polls)
    } else {
        declines(k)
    }
}

/// [`work_beside`] for a call made by an item that may be one of a [`work_beside_nesting`]
/// call's (a face's trim pieces): for such an item, its items are shared over the workers the
/// outer call holds, taken by those with no item of the outer call left; else as
/// [`work_beside`]. Their items are no nesting call's items: theirs they work out themselves.
pub(crate) fn work_beside_within<T: Send>(
    k: &Kernel,
    n: usize,
    work: impl Fn(&Kernel, usize) -> T + Sync,
) -> Option<Vec<(T, Counted)>> {
    if nesting_item() {
        if declines_within(k) {
            return None;
        }
        return on_copies(k, n, &work, false);
    }
    work_beside(k, n, work)
}

/// [`work_beside`]'s items, where `nesting` marks each as one of a [`work_beside_nesting`]
/// call's ([`NESTING_ITEM`]) while it is worked out.
fn share<T: Send>(
    k: &Kernel,
    n: usize,
    work: &(impl Fn(&Kernel, usize) -> T + Sync),
    nesting: bool,
) -> Option<Vec<(T, Counted)>> {
    if declines(k) {
        return None;
    }
    // (one call at a time: a call from another thread while the workers are busy works its
    // items itself, as its calls are already beside each other, rather than wait behind the
    // other call's items)
    let _held = PoolHeld::take()?;
    on_copies(k, n, work, nesting)
}

/// `work(kernel, i)` for every `i` in `0..n` over up to [`cores`] copies
/// ([`solidcore_par::run`]), each marked as one of [`work_beside`]'s workers and taking items on
/// a kernel of its own, made here from `k`. A copy that starts late finds no items left, so no
/// copy waits for another to start. `None` for fewer than 2 items or where one panics.
fn on_copies<T: Send>(
    k: &Kernel,
    n: usize,
    work: &(impl Fn(&Kernel, usize) -> T + Sync),
    nesting: bool,
) -> Option<Vec<(T, Counted)>> {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::{atomic::AtomicUsize, Mutex, PoisonError};
    let workers = cores().min(n);
    if workers < 2 {
        return None;
    }
    let next = AtomicUsize::new(0);
    let made: Vec<Mutex<Option<(T, Counted)>>> = (0..n).map(|_| Mutex::new(None)).collect();
    let kernels: Vec<Mutex<Option<Kernel>>> = (0..workers)
        .map(|_| Mutex::new(Some(k.worker_view())))
        .collect();
    let one = |copy: usize| {
        let wk = kernels
            .get(copy)
            .and_then(|slot| slot.lock().unwrap_or_else(PoisonError::into_inner).take());
        if let Some(wk) = wk {
            let _marked = MarkedWorker(A_WORKER.with(|w| w.replace(true)));
            let _nesting = NestingItem::enter(nesting);
            take_items(&wk, &next, &made, work);
        }
    };
    // (the caller's own copy hands its panic on)
    let done = catch_unwind(AssertUnwindSafe(|| {
        solidcore_par::run("solidcore-beside", workers, &one)
    }))
    .ok()?;
    if !done.into_iter().all(|done| done) {
        return None;
    }
    made.into_iter()
        .map(|slot| slot.into_inner().unwrap_or_else(PoisonError::into_inner))
        .collect()
}

/// An answer [`work_out_beside`] worked out on a worker, with the work it counted there.
#[derive(Debug)]
pub struct Beside<T> {
    answer: T,
    counted: Counted,
}

impl<T> Beside<T> {
    /// The answer, its counts not yet added to any kernel.
    pub fn answer(&self) -> &T {
        &self.answer
    }

    /// The answer, its counts added to `k`'s, as if `k` had worked it out itself. A caller
    /// takes exactly the answers it would have worked out itself.
    pub fn take(self, k: &Kernel) -> T {
        k.work_counters.add_counted(&self.counted);
        self.answer
    }

    /// The answer changed by `f`, its counts kept with it.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Beside<U> {
        Beside {
            answer: f(self.answer),
            counted: self.counted,
        }
    }

    /// The answer, its counts dropped: for an item whose caller does the work it counted
    /// again itself, and which keeps the answers it may take with their own counts
    /// ([`count_apart`]).
    pub fn uncounted(self) -> T {
        self.answer
    }
}

/// `work_beside` for the kernel's other crates: each item's [`Beside`] answer, in item
/// order; `None` where the caller works the items out itself (as `work_beside`).
pub fn work_out_beside<T: Send>(
    k: &Kernel,
    n: usize,
    work: impl Fn(&Kernel, usize) -> T + Sync,
) -> Option<Vec<Beside<T>>> {
    Some(
        work_beside(k, n, work)?
            .into_iter()
            .map(|(answer, counted)| Beside { answer, counted })
            .collect(),
    )
}

/// Whether [`work_out_beside`] works nothing out beside each other for `k`
/// (as `declines`): a caller asks first, before it lists its items.
pub fn works_alone(k: &Kernel) -> bool {
    declines(k)
}

/// `work(k)` with the work it counts on `k` kept apart, as a [`Beside`] answer: an item
/// of [`work_out_beside`] that works out several answers, of which its caller may take
/// some and not others, keeps each one's counts with it. The counts `k` held before are
/// left on it.
pub fn count_apart<R>(k: &Kernel, work: impl FnOnce(&Kernel) -> R) -> Beside<R> {
    let before = k.work_counters.take_counted();
    let answer = work(k);
    let counted = k.work_counters.take_counted();
    k.work_counters.add_counted(&before);
    Beside { answer, counted }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// `work_beside`, asked again while another test's call holds the workers.
    fn beside_when_free<T: Send>(
        k: &Kernel,
        n: usize,
        work: impl Fn(&Kernel, usize) -> T + Sync,
    ) -> Vec<(T, Counted)> {
        loop {
            if let Some(made) = work_beside(k, n, &work) {
                return made;
            }
            std::thread::yield_now();
        }
    }

    /// A call and the work-ahead batch stay within [`MOST_WORKERS`] even on many-core machines.
    #[test]
    fn a_call_and_round_stay_within_32_threads() {
        assert_eq!(workers_for(1), 1);
        assert_eq!(workers_for(8), 8);
        assert_eq!(workers_for(MOST_WORKERS), MOST_WORKERS);
        assert_eq!(workers_for(64), MOST_WORKERS);
        assert_eq!(workers_for(152), MOST_WORKERS);
        assert_eq!(one_round_for(1), 8);
        assert_eq!(one_round_for(8), 8);
        assert_eq!(one_round_for(MOST_WORKERS), MOST_WORKERS);
        assert_eq!(one_round_for(152), MOST_WORKERS);
        let round = one_round();
        assert!(
            round <= MOST_WORKERS,
            "one_round() is {round}, expected at most {MOST_WORKERS}"
        );
    }

    /// A call's items run on several threads at once, no more than [`cores`].
    #[test]
    fn shared_items_run_on_several_threads_within_the_cores() {
        let k = Kernel::default();
        if declines(&k) {
            return;
        }
        // (the threads another test's call has out are not this one's to use)
        let most = (0..50)
            .map(|_| {
                let made = beside_when_free(&k, 64, |_, _| {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                    std::thread::current().id()
                });
                let threads: std::collections::HashSet<_> =
                    made.into_iter().map(|(id, _)| id).collect();
                assert!(threads.len() <= cores(), "{} threads", threads.len());
                threads.len()
            })
            .find(|threads| *threads > 1);
        assert!(most.is_some(), "every item ran on the calling thread");
    }

    /// An item runs with the caller's Fast flags on whichever thread, its gates counted together.
    #[test]
    fn shared_items_keep_the_callers_shortcuts() {
        use crate::makepad_fast::{hits, set_shortcuts, shortcuts, skips, Gate, Shortcuts};
        let mut k = Kernel::default();
        set_shortcuts(&mut k, Shortcuts::FAST);
        if declines(&k) {
            return;
        }
        let made = beside_when_free(&k, 64, |wk, _| {
            skips(wk, Gate::TrimCarry) && shortcuts(wk) == Shortcuts::FAST
        });
        assert!(made.iter().all(|(fast, _)| *fast));
        assert_eq!(hits(&k), [0, 64, 0, 0]);
        let beside = k.spawn_beside(shortcuts).join();
        assert_eq!(beside, Some(Shortcuts::FAST));
    }

    #[test]
    fn answers_come_in_item_order_and_a_panic_leaves_the_next_call_working() {
        let k = Kernel::default();
        if declines(&k) {
            return;
        }
        for _ in 0..3 {
            let made = beside_when_free(&k, 200, |_, i| i * 3);
            let answers: Vec<usize> = made.into_iter().map(|(a, _)| a).collect();
            assert_eq!(answers, (0..200).map(|i| i * 3).collect::<Vec<_>>());
            // (an item that panics: the call gives none, and the next call works as before)
            let panicked = work_beside(&k, 50, |_, i| {
                assert!(i != 17, "item 17 panics");
                i
            });
            assert!(panicked.is_none());
        }
        assert!(!A_WORKER.with(core::cell::Cell::get));
    }

    /// A nesting call's items (a body's faces) share their own items (a face's pieces) out
    /// once more, answered in item order with each item's work; those items' own,
    /// and an item asking through plain `work_beside`, are worked out where asked.
    #[test]
    fn a_nesting_calls_items_share_their_own_items_once() {
        let k = Kernel::default();
        if declines(&k) {
            return;
        }
        let made = loop {
            let made = work_beside_nesting(&k, 16, |wk, i| {
                let inner = work_beside_within(wk, 8, |wk, j| {
                    wk.work_counters.add_mass_iso_evaluation();
                    let deeper = work_beside_within(wk, 4, |_, x| x).is_none();
                    (i * 100 + j, declines_within(wk), deeper)
                });
                (declines_within(wk), declines(wk), inner)
            });
            if let Some(made) = made {
                break made;
            }
            std::thread::yield_now();
        };
        assert_eq!(made.len(), 16);
        for (i, ((within, plain, inner), _)) in made.into_iter().enumerate() {
            assert!(!within && plain, "face {i}: {within} {plain}");
            let inner = inner.expect("a nesting item's items are shared");
            let answers: Vec<_> = inner.iter().map(|(a, _)| *a).collect();
            let want: Vec<_> = (0..8).map(|j| (i * 100 + j, true, true)).collect();
            assert_eq!(answers, want);
            for (_, counted) in &inner {
                assert_eq!(
                    format!("{counted:?}"),
                    format!("{:?}", one_iso_evaluation())
                );
            }
        }
        assert!(!nesting_item() && !declines(&k));
    }

    /// The counts of one iso evaluation, as an item counts it.
    fn one_iso_evaluation() -> Counted {
        let k = Kernel::default();
        k.work_counters.add_mass_iso_evaluation();
        k.work_counters.take_counted()
    }

    #[test]
    fn an_item_asking_for_items_of_its_own_works_them_out_itself() {
        let k = Kernel::default();
        if declines(&k) {
            return;
        }
        let made = beside_when_free(&k, 64, |wk, i| {
            (declines(wk), work_beside(wk, 8, |_, j| i + j).is_none())
        });
        assert!(made
            .iter()
            .all(|((declined, serial), _)| *declined && *serial));
        assert!(!declines(&k));
    }
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0032, patch 0033.
