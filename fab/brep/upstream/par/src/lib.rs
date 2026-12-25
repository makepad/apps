//! Work shared out over threads: the one way solidcore and its applications start threads that a
//! call waits for.
//!
//! [`run`] runs copies of a piece of work at once and returns when every copy has finished:
//!
//! - where a [`Pool`] is installed (a platform where std cannot start threads: a browser build
//!   with web workers), on the pool's workers;
//! - on the desktop, the first copy on the calling thread and each other on a thread of its own
//!   (std's scoped threads, with [`STACK`]), one fewer than the cores at most over the whole
//!   process: a copy past that runs on the calling thread after its own;
//! - elsewhere (a browser build without threads, or where threads cannot start), one after
//!   another on the calling thread.
//!
//! A caller asks [`threads`] first and shares its work out over that many copies, or works it out
//! itself where it is 1. [`map`] does that for a list of independent items.

#![forbid(unsafe_code)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

/// The stack of a thread [`run`] starts: solidcore's algorithms recurse (subdivision,
/// intersection, filleting), and its blend workers ask for 16 MiB.
pub const STACK: usize = 16 << 20;

/// Workers another crate provides, for a platform where std cannot start threads (the browser:
/// its web workers). Installed once with [`install`].
pub trait Pool: Sync {
    /// How many copies the pool runs at once for a call from the current thread; 1 on one of the
    /// pool's own workers, where a call runs its copies itself.
    fn threads(&self) -> usize;

    /// `work(i)` for every `i` in `0..copies`, each copy `true` where it finished. It returns
    /// only once every copy has finished or can no longer run (`false`: its worker failed), as
    /// `work` borrows from the caller's stack.
    fn run(&self, copies: usize, work: &(dyn Fn(usize) + Sync)) -> Vec<bool>;

    /// [`Self::run`] with `here` on the calling thread beside the copies, once. By default `here`
    /// runs after them (the browser, whose page thread may not wait on a lock the workers hold).
    fn run_beside(
        &self,
        copies: usize,
        work: &(dyn Fn(usize) + Sync),
        here: &mut dyn FnMut(),
    ) -> Vec<bool> {
        let done = self.run(copies, work);
        here();
        done
    }
}

static POOL: OnceLock<&'static dyn Pool> = OnceLock::new();

/// Install `pool` as the workers [`run`] uses from now on; `false` where one is installed already.
pub fn install(pool: &'static dyn Pool) -> bool {
    POOL.set(pool).is_ok()
}

/// The pool [`install`] installed, if any.
fn pool() -> Option<&'static dyn Pool> {
    POOL.get().copied()
}

/// The cores this process may use (`available_parallelism`, 1 where unknown), asked once.
#[cfg(not(target_arch = "wasm32"))]
fn cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from))
}

/// The threads [`run`] has started that still run, over the whole process.
#[cfg(not(target_arch = "wasm32"))]
static HELPERS: AtomicUsize = AtomicUsize::new(0);

/// One of the threads [`run`] may start, given back when dropped, also by a panic.
#[cfg(not(target_arch = "wasm32"))]
struct Helper;

#[cfg(not(target_arch = "wasm32"))]
impl Helper {
    /// `None` where one fewer than the cores already run: work shared out by work that is itself
    /// shared out would otherwise start a thread per core at each level.
    fn take() -> Option<Self> {
        let running = HELPERS.fetch_add(1, Ordering::Relaxed);
        // (a refused one is given back here, dropped)
        let helper = Helper;
        (running + 1 < cores()).then_some(helper)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Helper {
    fn drop(&mut self) {
        HELPERS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// How many copies of a call's work [`run`] runs at once from the current thread: the installed
/// pool's, else the cores on the desktop, else 1 (a browser build without threads).
#[must_use]
pub fn threads() -> usize {
    if let Some(pool) = pool() {
        return pool.threads().max(1);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        cores()
    }
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
}

/// `work(i)` for every `i` in `0..copies`, at once where the platform has threads (the module
/// docs), returning when all have finished: for each copy, whether it finished without a panic.
///
/// On the desktop the first copy runs on the calling thread, and a panic in it goes on to the
/// caller once the others have finished; a copy whose thread cannot start runs on the calling
/// thread after it. Elsewhere every copy's panic is caught and is that copy's `false`.
pub fn run(name: &str, copies: usize, work: &(dyn Fn(usize) + Sync)) -> Vec<bool> {
    if copies == 0 {
        return Vec::new();
    }
    if let Some(pool) = pool().filter(|p| p.threads() > 1) {
        return pool.run(copies, work);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if copies > 1 && cores() > 1 {
        return std::thread::scope(|scope| {
            let helpers: Vec<_> = (1..copies)
                .map(|i| {
                    let helper = Helper::take()?;
                    std::thread::Builder::new()
                        .name(name.to_owned())
                        .stack_size(STACK)
                        .spawn_scoped(scope, move || {
                            let _helper = helper;
                            work(i);
                        })
                        .ok()
                })
                .collect();
            work(0);
            let mut done = vec![true];
            for (i, helper) in (1..copies).zip(helpers) {
                done.push(match helper {
                    Some(h) => h.join().is_ok(),
                    None => catch_unwind(AssertUnwindSafe(|| work(i))).is_ok(),
                });
            }
            done
        });
    }
    let _ = name;
    (0..copies)
        .map(|i| catch_unwind(AssertUnwindSafe(|| work(i))).is_ok())
        .collect()
}

/// `here()` on the calling thread beside `work(i)` for every `i` in `0..copies`, run as [`run`]
/// runs them (each on a thread of its own on the desktop), returning when all have finished:
/// `here`'s answer and, for each copy, whether it finished without a panic. For work the
/// calling thread must do itself (it holds what cannot go to another thread).
///
/// Where a [`Pool`] runs the copies, `here` runs as [`Pool::run_beside`] says.
pub fn run_beside<R>(
    name: &str,
    copies: usize,
    work: &(dyn Fn(usize) + Sync),
    here: impl FnOnce() -> R,
) -> (R, Vec<bool>) {
    if let Some(pool) = pool().filter(|p| p.threads() > 1) {
        let (mut here, mut answer) = (Some(here), None);
        let done = pool.run_beside(copies, work, &mut || {
            if let Some(here) = here.take() {
                answer = Some(here());
            }
        });
        return (answer.expect("a pool runs `here`"), done);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if copies > 0 && cores() > 1 {
        return std::thread::scope(|scope| {
            let helpers: Vec<_> = (0..copies)
                .map(|i| {
                    std::thread::Builder::new()
                        .name(name.to_owned())
                        .stack_size(STACK)
                        .spawn_scoped(scope, move || work(i))
                        .ok()
                })
                .collect();
            let answer = here();
            let done = helpers
                .into_iter()
                .enumerate()
                .map(|(i, helper)| match helper {
                    Some(h) => h.join().is_ok(),
                    None => catch_unwind(AssertUnwindSafe(|| work(i))).is_ok(),
                })
                .collect();
            (answer, done)
        });
    }
    let _ = name;
    let answer = here();
    let done = (0..copies)
        .map(|i| catch_unwind(AssertUnwindSafe(|| work(i))).is_ok())
        .collect();
    (answer, done)
}

/// `f` on every item, spread over up to `most` copies ([`run`], at most [`threads`]), each
/// taking the next item not yet taken; results in item order, `None` where an item panicked.
pub fn map<T: Sync, R: Send>(
    name: &str,
    items: &[T],
    most: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<Option<R>> {
    let copies = threads().min(most).min(items.len());
    if copies < 2 {
        return items
            .iter()
            .map(|item| catch_unwind(AssertUnwindSafe(|| f(item))).ok())
            .collect();
    }
    let next = AtomicUsize::new(0);
    let made: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let take = |_copy: usize| loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let (Some(item), Some(slot)) = (items.get(i), made.get(i)) else {
            break;
        };
        let answer = catch_unwind(AssertUnwindSafe(|| f(item))).ok();
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = answer;
    };
    // (every item runs under `catch_unwind`, so no copy panics)
    let _ = run(name, copies, &take);
    made.into_iter()
        .map(|slot| slot.into_inner().unwrap_or_else(PoisonError::into_inner))
        .collect()
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0031, T1.
