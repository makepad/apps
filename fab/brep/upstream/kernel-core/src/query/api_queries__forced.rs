
    use super::{Result, SolidError};
    use std::cell::RefCell;

    thread_local! {
        /// Fail the shape of the face at this index in the pass's `faces`.
        static SHAPE: RefCell<Option<(usize, SolidError)>> = const { RefCell::new(None) };
        /// Fail the solve of this (face index, point index) pair.
        static SOLVE: RefCell<Option<(usize, usize, SolidError)>> = const { RefCell::new(None) };
    }

    /// Clears both forced failures when it is dropped, so one test cannot leak into another.
    pub(crate) struct Clear;

    impl Drop for Clear {
        fn drop(&mut self) {
            SHAPE.with(|c| *c.borrow_mut() = None);
            SOLVE.with(|c| *c.borrow_mut() = None);
        }
    }

    /// The shape of face `face` fails with `e` until the guard is dropped.
    pub(crate) fn shape(face: usize, e: SolidError) -> Clear {
        SHAPE.with(|c| *c.borrow_mut() = Some((face, e)));
        Clear
    }

    /// The solve of pair (`face`, `point`) fails with `e` until the guard is dropped.
    pub(crate) fn solve(face: usize, point: usize, e: SolidError) -> Clear {
        SOLVE.with(|c| *c.borrow_mut() = Some((face, point, e)));
        Clear
    }

    /// `r`, or the forced failure of face `face`'s shape.
    pub(crate) fn on_shape<T>(face: usize, r: Result<T>) -> Result<T> {
        match SHAPE.with(|c| {
            c.borrow()
                .as_ref()
                .filter(|(f, _)| *f == face)
                .map(|(_, e)| e.clone())
        }) {
            Some(e) => Err(e),
            None => r,
        }
    }

    /// `r`, or the forced failure of pair (`face`, `point`)'s solve.
    pub(crate) fn on_solve<T>(face: usize, point: usize, r: Result<T>) -> Result<T> {
        match SOLVE.with(|c| {
            c.borrow()
                .as_ref()
                .filter(|(f, p, _)| *f == face && *p == point)
                .map(|(_, _, e)| e.clone())
        }) {
            Some(e) => Err(e),
            None => r,
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
