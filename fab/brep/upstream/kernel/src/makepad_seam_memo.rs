//! Seam answers for repeated UV points within one line/surface solve.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::curve::curve::p5::CurveMemoKey;
use crate::kernel::Kernel;
use crate::math::Point2;
use crate::surface::surface::Surface;
use crate::Result;

/// The surface is fixed for the lifetime of the solver that owns this table.
#[derive(Debug, Default)]
pub(crate) struct SeamMemo(RefCell<Table>);

#[derive(Debug, Default)]
struct Table {
    /// The kernel inputs under which every answer was evaluated.
    kernel: Option<CurveMemoKey>,
    answers: HashMap<[u64; 2], bool>,
}

thread_local! {
    static HITS: Cell<u64> = const { Cell::new(0) };
    static VERIFY: Cell<bool> = const { Cell::new(false) };
}

/// Number of seam answers served from a memo on the current thread.
pub fn hits() -> u64 {
    HITS.with(Cell::get)
}

/// When enabled, evaluate every hit again and check its answer on this thread.
pub fn set_verify(on: bool) {
    VERIFY.with(|verify| verify.set(on));
}

/// Evaluates unseen points in place and caches successful answers when memos are enabled.
pub(crate) fn on_seam(
    memo: Option<&SeamMemo>,
    k: &Kernel,
    surf: &Surface,
    uv: Point2,
) -> Result<bool> {
    let evaluate = || Ok(surf.is_on_seam(k, uv, None)?.on_seam);
    let Some(memo) = memo else {
        return evaluate();
    };
    let kernel = CurveMemoKey::of_kernel(k);
    let bits = [uv.x.to_bits(), uv.y.to_bits()];
    let cached = {
        let mut table = memo.0.borrow_mut();
        if table.kernel != kernel {
            table.answers.clear();
            table.kernel = kernel;
        }
        table.answers.get(&bits).copied()
    };
    if let Some(answer) = cached {
        if VERIFY.with(Cell::get) {
            assert_eq!(evaluate()?, answer, "seam answer changed at UV bits {bits:x?}");
        }
        HITS.with(|hits| hits.set(hits.get() + 1));
        return Ok(answer);
    }
    let answer = evaluate()?;
    if kernel.is_some() {
        memo.0.borrow_mut().answers.insert(bits, answer);
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "makepad_seam_memo_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0014, T1.
