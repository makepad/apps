//! The app's task pool as the exact B-rep kernel's workers.

use makepad_csg_brep_model::{on_helper_stack, par};
use makepad_widgets::makepad_platform::thread::TaskPool;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::ThreadId;

/// The kernel's shared work over the pool's workers, its caller working too. A copy no worker has
/// taken runs on the caller, so a busy pool only makes it slower.
///
/// The scope runs at its caller's job class. The B-rep worker is no pool job, so its copies are
/// Background's.
struct KernelPool {
    pool: TaskPool,
    ui_thread: ThreadId,
}

/// Gives the kernel the app's workers. Called on the UI thread, once for the process: a later
/// call keeps the first pool.
pub fn install(pool: TaskPool) {
    par::install(Box::leak(Box::new(KernelPool::new(pool))));
}

impl KernelPool {
    fn new(pool: TaskPool) -> KernelPool {
        KernelPool { pool, ui_thread: std::thread::current().id() }
    }

    /// `here` on the calling thread beside `work(i)` for each `i` in `copies`, on the workers.
    fn share(&self, copies: std::ops::Range<usize>, work: &(dyn Fn(usize) + Sync), here: impl FnOnce()) -> Vec<bool> {
        let caller = std::thread::current().id();
        let done: Vec<_> = copies.clone().map(|_| AtomicBool::new(false)).collect();
        self.pool.scope(|scope| {
            for (copy, done) in copies.zip(&done) {
                scope.spawn(move || {
                    let share = || work(copy);
                    // a worker's own stack is too small for the kernel
                    let ok = if std::thread::current().id() == caller { finishes(share) } else { on_helper_stack(&share) };
                    done.store(ok, Ordering::Release);
                });
            }
            here();
        });
        done.into_iter().map(AtomicBool::into_inner).collect()
    }
}

fn finishes(work: impl FnOnce()) -> bool {
    catch_unwind(AssertUnwindSafe(work)).is_ok()
}

impl par::Pool for KernelPool {
    /// 1 on the UI thread, which a scope would block, and once the pool is closed: the kernel then
    /// works alone.
    fn threads(&self) -> usize {
        if std::thread::current().id() == self.ui_thread { 1 } else { self.pool.worker_count() + 1 }
    }

    fn run(&self, copies: usize, work: &(dyn Fn(usize) + Sync)) -> Vec<bool> {
        if self.threads() < 2 {
            return (0..copies).map(|copy| finishes(|| work(copy))).collect();
        }
        let mut first = true;
        let mut done = self.share(1..copies.max(1), work, || first = copies == 0 || finishes(|| work(0)));
        done.insert(0, first);
        done.truncate(copies);
        done
    }

    fn run_beside(&self, copies: usize, work: &(dyn Fn(usize) + Sync), here: &mut dyn FnMut()) -> Vec<bool> {
        if self.threads() < 2 {
            here();
            return self.run(copies, work);
        }
        self.share(0..copies, work, here)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_widgets::Cx;
    use par::Pool;
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// Each copy once, a panic its own copy's, `here` once. Returns the threads that worked.
    fn check(pool: &KernelPool) -> HashSet<ThreadId> {
        let threads = Mutex::new(HashSet::new());
        let ran: Vec<_> = (0..16).map(|_| AtomicBool::new(false)).collect();
        let work = |copy: usize| {
            assert!(!ran[copy].swap(true, Ordering::Relaxed), "copy {copy} ran twice");
            threads.lock().unwrap().insert(std::thread::current().id());
            std::thread::sleep(std::time::Duration::from_millis(2));
            if copy == 5 {
                std::panic::resume_unwind(Box::new("copy 5"));
            }
        };
        let want: Vec<_> = (0..16).map(|copy| copy != 5).collect();
        assert_eq!(pool.run(16, &work), want);
        assert!(ran.iter().all(|ran| ran.swap(false, Ordering::Relaxed)));
        let mut here = 0;
        assert_eq!(pool.run_beside(16, &work, &mut || here += 1), want);
        assert_eq!(here, 1);
        assert!(ran.iter().all(|ran| ran.swap(false, Ordering::Relaxed)));
        // copies that share out copies of their own
        let inner = Mutex::new(0);
        assert_eq!(pool.run(4, &|_| {
            assert_eq!(pool.run(4, &|_| *inner.lock().unwrap() += 1), [true; 4]);
        }), [true; 4]);
        assert_eq!(inner.into_inner().unwrap(), 16);
        assert!(pool.run(0, &work).is_empty());
        threads.into_inner().unwrap()
    }

    #[test]
    fn kernel_work_runs_on_the_pools_workers_and_alone_without_them() {
        let pool = KernelPool::new(Cx::new(Box::new(|_, _| {})).task_pool());
        let ui: HashSet<_> = [std::thread::current().id()].into();
        assert_eq!(pool.threads(), 1);
        assert_eq!(check(&pool), ui, "the UI thread works alone");
        let (threads, workers) = std::thread::scope(|scope| scope.spawn(|| (pool.threads(), check(&pool))).join().unwrap());
        assert_eq!(threads, pool.pool.worker_count() + 1);
        assert_eq!(workers.len() > 1, threads > 1, "{} of {threads} threads worked", workers.len());

        let closed = KernelPool::new(TaskPool::closed());
        std::thread::scope(|scope| scope.spawn(|| {
            assert_eq!(closed.threads(), 1);
            assert_eq!(check(&closed), [std::thread::current().id()].into(), "a closed pool leaves the caller alone");
        }).join().unwrap());
    }
}
