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
mod tests {
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::surface::cone::Cone;

    #[test]
    fn a_kept_seam_answer_equals_a_fresh_one() -> Result<()> {
        let mut k = Kernel::default();
        k.memoize_curve_caches = true;
        let cylinder = Surface::from(Cone::create_canonical_cylinder(&k, &Axis2Placement::IDENTITY, 1.0)?);
        let domain = cylinder.natural_uv_domain_with_nurb(&k)?;
        let interior = domain.mid();
        let seam = Point2::new(domain.min().x, interior.y);
        let memo = SeamMemo::default();
        let ask_twice = |k: &Kernel| -> Result<()> {
            for (uv, expected) in [(seam, true), (interior, false)] {
                let fresh = cylinder.is_on_seam(k, uv, None)?.on_seam;
                assert_eq!(fresh, expected, "unit cylinder seam classification at {uv:?}");
                for _ in 0..2 {
                    assert_eq!(on_seam(Some(&memo), k, &cylinder, uv)?, fresh,
                        "unit cylinder memo differs from fresh evaluation at {uv:?}");
                }
            }
            Ok(())
        };
        set_verify(true);
        let before = hits();
        ask_twice(&k)?;
        assert_eq!(hits() - before, 2, "each repeated UV must hit once");

        k.tolerances.zone_tol_3d *= 2.0;
        let before_change = hits();
        let fresh = cylinder.is_on_seam(&k, seam, None)?.on_seam;
        assert_eq!(on_seam(Some(&memo), &k, &cylinder, seam)?, fresh,
            "the new tolerance must give the fresh seam answer");
        assert_eq!(hits(), before_change, "a change of tolerance must miss at a kept UV");

        k.memoize_curve_caches = false;
        ask_twice(&k)?;
        assert_eq!(hits(), before_change, "disabled memos must serve neither point");
        set_verify(false);
        Ok(())
    }
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0014.
