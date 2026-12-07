//! The foot blend as a body ([`foot_blend_body`]): the kernel's blend set by its legs, not by a
//! rolling ball (`solidcore::blend::foot_blend`), along one edge of a body, built as a solid of
//! its own beside the body, which is only read. Its section between the two feet is the chord
//! (no sagitta) or an arc that rises (a positive sagitta) or sinks (a negative one) by the
//! sagitta at its middle; its ends are square, planar caps in the plane square to the edge.
//!
//! A general blend: any application joining two faces along an edge with a fillet of given legs
//! (a weld bead, a sealant bead, a glue line) builds it here and decides itself what to do with
//! the body (unite it, show it, measure it).

use solidcore::blend::foot_blend::{FootBlend, WELD_FIT_TOLERANCE};

use crate::body::{finish, Body, Expect};
use crate::order::Order;
use crate::session::read_body;
use crate::{Error, Result};

/// The foot blend along edge `edge` (its index in `order`) of `body`, as a closed solid of its
/// own: on each of the edge's two faces a foot at that face's leg (`legs`, the first on the
/// face the kernel reads first at the edge) from the edge, measured straight from it in the
/// plane square to the edge, and between the feet the chord or, for a sagitta that is not
/// zero, the arc that far off it at its middle. `body` is only read.
///
/// # Errors
/// - [`Error::Argument`] for an index past the edges, a leg that is not a positive number, or a
///   sagitta that is not a number;
/// - the kernel's refusal of an edge not between two faces meeting in an inside corner, or of
///   legs or a sagitta that do not build (naming a size that does, where one is proved).
pub fn foot_blend_body(
    body: &Body,
    order: &Order,
    edge: usize,
    legs: [f64; 2],
    sagitta: f64,
) -> Result<Body> {
    if !(legs.iter().all(|l| l.is_finite() && *l > 0.0) && sagitta.is_finite()) {
        return Err(Error::Argument);
    }
    let picked = *order.edges.get(edge).ok_or(Error::Argument)?;
    // the body is only read: the result is a new body
    read_body("foot_blend_body", body, |k, b| {
        let blend = FootBlend::of_edge(k, b, picked, None)?;
        let made = blend.body(k, legs, sagitta, WELD_FIT_TOLERANCE)?;
        finish(k, made, Expect::SOLID)
    })
    .and_then(|r| r.map(Body::new))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "foot_blend_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
