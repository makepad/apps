//! The fills beside curved faces of one blend, kept while it is tried more than one way.
//!
//! Not upstream. A round refused with its turns mitred is tried again with other turns. A corner
//! no turn comes to is the same corner both times, and beside a curved face its fill can take
//! tens of seconds, all the more where no degree gives one. Between [`keep_curved_fills`] and the
//! end of its [`KeptFills`], a fill asked for again on this thread is the one made before.
//!
//! The fill is a function of its input alone ([`super::curved::graph_g1_curved`]), and every
//! number of it is compared to the last bit, so an answer kept is the answer that would be made.

use core::cell::RefCell;
use core::marker::PhantomData;

use super::curved::CurvedInput;
use super::{Fill, FillStats, Refusal};

/// What a fill was asked with, its answer, and its counts.
type Kept = (Vec<u64>, Result<Fill, Refusal>, FillStats);

std::thread_local! {
    /// The fills kept on this thread; `None` outside every [`KeptFills`].
    static KEPT: RefCell<Option<Vec<Kept>>> = const { RefCell::new(None) };
}

/// Fills are kept on this thread until this is dropped ([`keep_curved_fills`]).
#[derive(Debug)]
#[must_use]
pub struct KeptFills {
    /// Whether this is the outermost one, which drops what was kept.
    outermost: bool,
    /// It is dropped on the thread it was made on.
    here: PhantomData<*const ()>,
}

/// Keeps the fills beside curved faces that this thread makes until the answer is dropped.
pub fn keep_curved_fills() -> KeptFills {
    let outermost = KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        let outermost = kept.is_none();
        kept.get_or_insert_with(Vec::new);
        outermost
    });
    KeptFills {
        outermost,
        here: PhantomData,
    }
}

impl Drop for KeptFills {
    fn drop(&mut self) {
        if self.outermost {
            KEPT.with(|kept| kept.replace(None));
        }
    }
}

/// Every number of `input`, as bits, each list after its length. All fields are named, so that
/// one added to the input is not forgotten here.
fn bits(input: &CurvedInput<'_>) -> Vec<u64> {
    let CurvedInput {
        faces,
        above,
        jets,
        qs,
        round,
        face,
        rev,
        spring_lifts,
        tol,
        margin,
    } = *input;
    let mut out = vec![tol.to_bits(), u64::from(margin), faces.len() as u64];
    for f in faces {
        let super::Face {
            point,
            normal,
            kind,
            axis,
            radius,
            slope,
            side,
        } = *f;
        out.push(kind as u64);
        for v in [point, normal, axis] {
            out.extend([v.x, v.y, v.z].map(f64::to_bits));
        }
        out.extend([radius, slope, side].map(f64::to_bits));
    }
    for list in [above, rev] {
        out.push(list.len() as u64);
        out.extend(list.iter().map(|&b| u64::from(b)));
    }
    for list in [qs, round, face] {
        out.push(list.len() as u64);
        out.extend(list.iter().map(|&i| i as u64));
    }
    out.push(spring_lifts.len() as u64);
    out.extend(spring_lifts.iter().map(|x| x.to_bits()));
    out.push(jets.len() as u64);
    for jet in jets {
        out.push(jet.len() as u64);
        for row in jet {
            out.push(row.len() as u64);
            for h in row {
                out.extend(h.iter().map(|x| x.to_bits()));
            }
        }
    }
    out
}

/// `make`'s answer for `input`, or where fills are kept and one was made for the same input, that
/// one, and its counts into `stats`. An attempt told to stop is no answer and is not kept.
pub(super) fn kept_or(
    input: &CurvedInput<'_>,
    stats: &mut FillStats,
    make: impl FnOnce(&mut FillStats) -> Result<Fill, Refusal>,
) -> Result<Fill, Refusal> {
    if KEPT.with(|kept| kept.borrow().is_none()) {
        return make(stats);
    }
    let asked = bits(input);
    let found = KEPT.with(|kept| {
        let kept = kept.borrow();
        let same = kept.iter().flatten().find(|k| k.0 == asked);
        same.map(|k| (k.1.clone(), k.2))
    });
    if let Some((answer, counts)) = found {
        *stats = counts;
        return answer;
    }
    let answer = make(stats);
    let stopped = matches!(&answer, Err(r) if r.error.is_cancelled());
    if !stopped {
        KEPT.with(|kept| {
            if let Some(kept) = kept.borrow_mut().as_mut() {
                kept.push((asked, answer.clone(), *stats));
            }
        });
    }
    answer
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test helpers
#[path = "kept_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
