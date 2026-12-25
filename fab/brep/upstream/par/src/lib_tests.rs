
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn every_copy_runs_once() {
        let seen: Vec<AtomicU32> = (0..6).map(|_| AtomicU32::new(0)).collect();
        let done = run("test", 6, &|i| {
            seen[i].fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(done, vec![true; 6]);
        assert!(seen.iter().all(|s| s.load(Ordering::Relaxed) == 1));
        assert!(run("test", 0, &|_| {}).is_empty());
    }

    #[test]
    fn a_helper_copys_panic_is_its_own() {
        let done = run("test", 3, &|i| assert!(i != 2, "two"));
        assert_eq!(done, vec![true, true, false]);
    }

    std::thread_local! {
        /// How many copies this thread is inside of.
        static INSIDE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Copies that share out copies of their own all run, on no more threads than the cores.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn helpers_stay_within_the_cores() {
        let [ran, busy, most] = [0; 3].map(AtomicUsize::new);
        let on_this_thread = |work: &dyn Fn()| {
            if INSIDE.replace(INSIDE.get() + 1) == 0 {
                let now = busy.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
            }
            work();
            INSIDE.set(INSIDE.get() - 1);
            if INSIDE.get() == 0 {
                busy.fetch_sub(1, Ordering::SeqCst);
            }
        };
        let copies = 2 * cores();
        let done = run("test", copies, &|_| {
            on_this_thread(&|| {
                let inner = run("test", copies, &|_| {
                    on_this_thread(&|| {
                        std::thread::sleep(std::time::Duration::from_micros(50));
                        ran.fetch_add(1, Ordering::Relaxed);
                    });
                });
                assert!(inner.iter().all(|done| *done));
            });
        });
        assert!(done.iter().all(|done| *done));
        assert_eq!(ran.into_inner(), copies * copies);
        assert!(most.into_inner() <= cores());
    }

    #[test]
    fn here_runs_beside_the_copies() {
        let seen: Vec<AtomicU32> = (0..3).map(|_| AtomicU32::new(0)).collect();
        let (answer, done) = run_beside(
            "test",
            3,
            &|i| {
                seen[i].fetch_add(1, Ordering::Relaxed);
            },
            || 7,
        );
        assert_eq!((answer, done), (7, vec![true; 3]));
        assert!(seen.iter().all(|s| s.load(Ordering::Relaxed) == 1));
    }

    #[test]
    fn map_keeps_order_and_loses_only_a_panicking_item() {
        let items: Vec<u32> = (0..1000).collect();
        let out = map("test", &items, 8, |x| {
            assert!(*x != 7, "a panicking item is that item's loss");
            x * 3
        });
        assert_eq!(out.len(), 1000);
        for (i, r) in out.iter().enumerate() {
            assert_eq!(*r, (i != 7).then_some(3 * u32::try_from(i).unwrap()));
        }
    }

    /// `depth` frames of recursion, each holding 64 KiB on the stack: 60 is 3.75 MiB (twice that
    /// unoptimised), past the 2 MiB Rust gives a thread and within [`STACK`].
    #[allow(clippy::large_stack_arrays)]
    fn deep(depth: u8) -> u64 {
        let frame = std::hint::black_box([depth; 64 * 1024]);
        let here = u64::from(frame[usize::from(depth)]);
        if depth == 0 {
            here
        } else {
            here + deep(depth - 1)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn helper_threads_have_the_kernels_stack() {
        let want: u64 = (0..=60).sum();
        let got = std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(|| map("deep", &[60u8; 4], 4, |&d| deep(d)))
            .unwrap()
            .join()
            .unwrap();
        assert!(got.iter().all(|r| *r == Some(want)), "{got:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
