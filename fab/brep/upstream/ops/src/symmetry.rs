//! Whether solids are their own mirror image in a plane ([`mirror_symmetric`]).

use crate::affine::reflection;
use crate::boolean::{boolean, union_all, BooleanOp};
use crate::session::with_body;
use crate::{Body, Error, Result};
use solidcore::query::api_queries::mirrored_vertex_off_boundary;
use solidcore::topology::BrepId;
use solidcore::Point3;

/// Whether the material of `parts`, solids already placed in one frame, is its own mirror image
/// in the plane through `origin` square to `normal`: the parts joined, less their mirror image,
/// leaves nothing. Decided on the faces and edges by the boolean, so a feature of any size above
/// the kernel's tolerance counts. A reflection keeps volume, so one difference is enough.
///
/// A plane that takes a vertex of the joined parts far from all their faces is refused without
/// the mirror and the difference ([`mirrored_vertex_off_boundary`]), which take seconds on a
/// part with hundreds of faces.
///
/// # Errors
/// [`Error::Argument`] for no parts or a plane that is not one; the kernel's error where a join,
/// the mirror or the difference fails.
pub fn mirror_symmetric(parts: Vec<Body>, origin: [f64; 3], normal: [f64; 3]) -> Result<bool> {
    decide(parts, origin, normal, &mut 0)
}

/// [`mirror_symmetric`], adding to `images` each mirrored copy it makes.
fn decide(
    mut parts: Vec<Body>,
    origin: [f64; 3],
    normal: [f64; 3],
    images: &mut usize,
) -> Result<bool> {
    let matrix = reflection(origin, normal)?;
    let whole = match parts.len() {
        0 => return Err(Error::Argument),
        1 => parts.pop().ok_or(Error::Argument)?,
        _ => union_all(parts)?,
    };
    if ruled_out(&whole, origin, normal)? {
        return Ok(false);
    }
    *images += 1;
    let image = whole.copy()?;
    image.transform(&matrix)?;
    match boolean(whole, image, BooleanOp::Subtract) {
        Ok(left) => Ok(left.is_none()),
        Err(Error::EmptyRefuted { .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Whether [`mirrored_vertex_off_boundary`] rules the plane out for `whole`, asked of a copy: the
/// solve may leave trim curves on the body it reads, and the difference must see `whole` as given.
/// A filter that cannot run rules nothing out, so the difference answers; only a stop ends the call.
fn ruled_out(whole: &Body, origin: [f64; 3], normal: [f64; 3]) -> Result<bool> {
    let [ox, oy, oz] = origin;
    let [nx, ny, nz] = normal;
    let proved = with_body("mirror_symmetric", &whole.copy()?, |k, b| {
        mirrored_vertex_off_boundary(
            k,
            b,
            BrepId::from_index(0),
            Point3::new(ox, oy, oz),
            Point3::new(nx, ny, nz),
        )
    });
    match proved {
        Ok(off) => Ok(off),
        Err(Error::Cancelled) => Err(Error::Cancelled),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
#[path = "symmetry_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
