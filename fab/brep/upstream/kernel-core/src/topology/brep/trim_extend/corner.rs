//! How far each picked edge of a sheet moves so that the faces meeting at corners end on one
//! point of the side they share ([`corner_distances`]), each face's trim grown as one face's is
//! (a plane's by [`super::extend_trim`], a curved face's by
//! [`super::curved::extend_trim_on_surface`]).
//!
//! Not upstream. Where two picked edges end at a vertex of a side their faces share (a corner:
//! two walls' tops at the edge between the walls), each face's grown trim carries that side on,
//! along the geodesic leaving its end along its tangent, to where the face's moved edge meets it.
//! When a face's edge is trimmed within its surface, the two faces generally carry the side to
//! different points: each moved edge lies `distance` from its own edge across its own face, and
//! the two edges meet the side at different angles (a wall whose top falls more steeply away
//! from the corner reaches farther up it). The corner is the farther of the two, so that every
//! face moves out at least `distance`: the face that falls short moves its edge on, still
//! parallel to the old one across its surface (its geodesic offset, by a longer distance), until
//! its moved edge meets the carried side there. On a plane with a straight edge that distance is
//! exact ([`super::through_distance`]: the corner's distance from the edge's line); on any other
//! face it is found by the secant rule on how far along the side the face's corner lies, from the
//! grown trims themselves, to within half the body's tolerance (the corners the stitch then
//! makes one). A face whose edge has corners at both ends is moved for each in turn, the rounds
//! repeated until every corner is one point, as many rounds as faces (a chain settles one face a
//! round); distances only grow. The two faces must carry the side along the same curve: where
//! they reach as far along it at different points (a side that is a geodesic of one face but not
//! of the other), their extensions part and the corner is refused.
//!
//! Only the distances are made here: the faces are grown by them through each face's own
//! extension, and sewn, by the caller. A corner neither of whose faces grows its trim (both
//! edges whole sides of their faces' boxes, whose sides the box extension continues as they
//! are) is not moved: its faces already meet.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::surface::extend::Continuity;
use crate::topology::brep::side_extend::{faces_of, is_plane};
use crate::topology::{Brep, EdgeId, FaceId};

use super::curved::extend_trim_on_surface;
use super::{extend_trim, is_straight, loops_of, through_distance, TrimExtension};

const OP: &str = "topology::brep::trim_extend::corner::corner_distances";

/// How far, as a multiple of the distance, a face that falls short of a corner may move its edge
/// to meet it: a face that would have to move farther meets the side at a very different angle
/// from the other face's, and its extension would run far past what was asked.
pub const STRETCH: f64 = 4.0;

/// Secant steps that find the distance a face moves to meet a corner.
const STEPS: u32 = 24;

/// The refusal of two faces that carry the side they share along different curves.
const PARTS: &str =
    "the faces carry the side they share on along different curves: their extensions part";

/// The refusal of a face with another picked edge that must move on to meet a corner.
const TWO: &str = "a face with another picked edge would have to move on to meet its \
     neighbour at a corner (it grows once, by one distance, past all its picked edges)";

/// The refusal of a face that would have to move more than [`STRETCH`] times the distance.
const SHALLOW: &str = "a face would have to move its edge more than four times the distance to \
     meet its neighbour at the corner (they meet the side they share at very different angles)";

fn unsupported(reason: &'static str) -> SolidError {
    SolidError::Unsupported {
        operation: OP,
        reason,
    }
}

/// A corner: the side `side` two picked faces share, the vertex `at` where it meets both picked
/// edges and its other end `far`, and the picks (indices) on either side.
struct Corner {
    side: EdgeId,
    at: Point3,
    far: Point3,
    a: usize,
    b: usize,
}

/// A pick's face and edge, the sides at its edge's ends in the face's outer loop, and whether
/// the edge is straight.
struct Pick {
    face: FaceId,
    edge: EdgeId,
    sides: [EdgeId; 2],
    straight: bool,
}

/// How far each picked edge of sheet `b` (`picks`: a face and an edge of its outer loop that no
/// other face shares) moves across its face, in the order of the picks, so that the faces
/// meeting at corners (a side two picked faces share, between their picked edges) end on one
/// point of it (module docs): `distance`, or farther for a face that moves on to meet a corner.
/// `trimmed` says, for each pick, whether its face grows its trim within its surface (its edge
/// not a whole side of the face's box, or the face not its surface's whole box, or holed): only
/// corners with such a face are solved, the others left at `distance`. Each face is modelled as
/// it grows alone ([`extend_trim`] on a plane, [`extend_trim_on_surface`] on a curved surface,
/// continued as `how` says), at every distance: a side is told kept from lengthened within half
/// the distance where that is under ten of the tolerance, so a short distance is solved as a long
/// one is. Every pick is checked before anything is solved, flagged trimmed or not (its face's
/// alone, on its outer loop); what is not a corner (a free side, a side three faces share, a
/// neighbour with no pick ending there) is left at `distance`, as its faces grow without one.
/// `b` is only read.
///
/// # Errors
///
/// - `InvalidInput`: a distance not finite and positive; no picks, or not as many `trimmed` as
///   picks; a picked edge not on its face's outer loop, or not its face's alone (shared with
///   another face, or another face's);
/// - `Unsupported`: a face with another picked edge that must move on to meet a corner (a face
///   at a corner whose faces already meet keeps the distance, whatever else is picked on it); a
///   face's grown trim that does not keep the side or carry it on, or whose corner does not move
///   on along it as the face's edge moves out; a face that would have to move more than
///   [`STRETCH`] times the distance; two faces that carry their side along different curves
///   (their extensions part); corners whose faces keep moving each other on past as many rounds
///   as faces;
/// - `NotConverged`: the secant rule not meeting a corner within half the tolerance in
///   twenty-four steps;
/// - those of the faces' grown trims ([`extend_trim`], [`extend_trim_on_surface`]).
pub fn corner_distances(
    k: &mut Kernel,
    b: &Brep,
    picks: &[(FaceId, EdgeId)],
    trimmed: &[bool],
    distance: f64,
    how: Continuity,
) -> Result<Vec<f64>> {
    if !(distance.is_finite() && distance > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a distance not finite and positive",
        ));
    }
    if picks.is_empty() || trimmed.len() != picks.len() {
        return Err(SolidError::invalid_input(
            OP,
            "no edge picked, or not as many trimmed flags as picks",
        ));
    }
    let tol = b.tolerance();
    // every pick an edge of its face's outer loop that no other face shares, whatever is solved
    for &(f, e) in picks {
        if faces_of(b, e)?.as_slice() != [f] {
            return Err(SolidError::invalid_input(
                OP,
                "a picked edge that is not its face's alone (shared with another face, or another face's)",
            ));
        }
        if !crate::topology::face::p4::edges(b, f, None, true, None)?.contains(&e) {
            return Err(SolidError::invalid_input(
                OP,
                "an edge not on its face's outer loop (an edge of a hole)",
            ));
        }
    }
    let mut moved: Vec<f64> = picks.iter().map(|_| distance).collect();
    // nothing trimmed, nothing to solve (an untrimmed face's trim is not read: its extension is
    // the box route's, unchanged)
    if !trimmed.contains(&true) {
        return Ok(moved);
    }
    let mut found: Vec<Option<Pick>> = Vec::new();
    for (&(f, e), &t) in picks.iter().zip(trimmed) {
        // an untrimmed face whose loops the trim's model cannot read (a vertex loop: an apex)
        // only takes no part in a corner
        found.push(match pick_at(k, b, f, e) {
            Ok(p) => p,
            Err(err) if t || err.is_unported_or_cancelled() => return Err(err),
            Err(_) => None,
        });
    }
    let corners: Vec<Corner> = corners_of(b, &found, trimmed)?
        .into_iter()
        .filter(|c| trimmed.get(c.a) == Some(&true) || trimmed.get(c.b) == Some(&true))
        .collect();
    if corners.is_empty() {
        return Ok(moved);
    }
    // each face at a corner grown by the distance, then moved on where it falls short of one
    let meet = 0.5 * tol;
    let near = kept_within(distance, tol);
    let mut made: Vec<Option<TrimExtension>> = picks.iter().map(|_| None).collect();
    for c in &corners {
        for i in [c.a, c.b] {
            let p = pick_of(&found, i)?;
            if made.get(i).is_some_and(Option::is_none) {
                let g = grow(k, b, p.face, p.edge, distance, how)?;
                if let Some(slot) = made.get_mut(i) {
                    *slot = Some(g);
                }
            }
        }
    }
    let mut settled = false;
    for _ in 0..=found.len() {
        let mut changed = false;
        for c in &corners {
            let pa = corner_on(grown_of(&made, c.a)?, c, near)?;
            let pb = corner_on(grown_of(&made, c.b)?, c, near)?;
            if (pa - pb).length() <= meet {
                continue;
            }
            // the face whose corner is the nearer moves on to the farther
            let (short, from, target) = if (pa - c.at).length() < (pb - c.at).length() {
                (c.a, pa, pb)
            } else {
                (c.b, pb, pa)
            };
            let p = pick_of(&found, short)?;
            // the face grows once by one distance past all its picked edges: one that must move
            // on for this corner would move its other edges on too
            if picks
                .iter()
                .enumerate()
                .any(|(n, q)| n != short && q.0 == p.face)
            {
                return Err(unsupported(TWO));
            }
            let now = *moved
                .get(short)
                .ok_or_else(|| SolidError::invalid_input(OP, "a pick"))?;
            let (d, m) = reach(k, b, p, how, c, (now, from), target, distance, meet)?;
            // a face that must move no farther to meet the farther point carries the side
            // elsewhere: the faces part
            if d <= now {
                return Err(unsupported(PARTS));
            }
            if let (Some(x), Some(y)) = (moved.get_mut(short), made.get_mut(short)) {
                *x = d;
                *y = Some(m);
            }
            changed = true;
        }
        if !changed {
            settled = true;
            break;
        }
    }
    if !settled {
        return Err(unsupported(
            "corners whose faces keep moving each other on (a ring of corners that does not settle)",
        ));
    }
    Ok(moved)
}

/// Pick `i`, read.
fn pick_of(found: &[Option<Pick>], i: usize) -> Result<&Pick> {
    found
        .get(i)
        .and_then(Option::as_ref)
        .ok_or_else(|| SolidError::invalid_input(OP, "a pick at a corner"))
}

/// The grown trim of pick `i`, made for its corner.
fn grown_of(made: &[Option<TrimExtension>], i: usize) -> Result<&TrimExtension> {
    made.get(i)
        .and_then(Option::as_ref)
        .ok_or_else(|| SolidError::invalid_input(OP, "a pick at a corner"))
}

/// Pick `e` of face `f`: the edges before and after it in the face's outer loop (the sides at
/// its start and end), and whether it is straight; `None` for an outer loop of fewer than three
/// edges (a closed rim, a half disc), which has no side at a corner: its distance is left.
fn pick_at(k: &Kernel, b: &Brep, f: FaceId, e: EdgeId) -> Result<Option<Pick>> {
    let loops = loops_of(k, b, f)?;
    let outer = loops
        .first()
        .ok_or_else(|| SolidError::invalid_input(OP, "a face without loops"))?;
    let n = outer.len();
    let at = outer
        .iter()
        .position(|u| u.edge == e)
        .ok_or_else(|| SolidError::invalid_input(OP, "an edge not on its face's outer loop"))?;
    if n < 3 {
        return Ok(None);
    }
    // the loop's neighbours of `at`, round its end (no division: `at` < `n`)
    let before = outer
        .get(if at == 0 { n - 1 } else { at - 1 })
        .ok_or_else(|| SolidError::invalid_input(OP, "the edge before"))?;
    let after = outer
        .get(if at + 1 == n { 0 } else { at + 1 })
        .ok_or_else(|| SolidError::invalid_input(OP, "the edge after"))?;
    let picked = outer
        .get(at)
        .ok_or_else(|| SolidError::invalid_input(OP, "the picked edge"))?;
    Ok(Some(Pick {
        face: f,
        edge: e,
        sides: [before.edge, after.edge],
        straight: is_straight(&picked.curve, b.tolerance())?,
    }))
}

/// The end of `side` that edge `e` shares, and its other end.
fn shared_end(b: &Brep, e: EdgeId, side: EdgeId) -> Result<(Point3, Point3)> {
    let [e0, e1] = b.edge(e)?.vertices;
    let [s0, s1] = b.edge(side)?.vertices;
    let (at, far) = if s0 == e0 || s0 == e1 {
        (s0, s1)
    } else if s1 == e0 || s1 == e1 {
        (s1, s0)
    } else {
        return Err(SolidError::invalid_input(
            OP,
            "a side that does not meet the picked edge",
        ));
    };
    Ok((b.vertex(at)?.point, b.vertex(far)?.point))
}

/// The corners of the picks: each end of a side at a picked edge's end that one other face
/// shares, with that face's pick ending there too, a trimmed face (`trimmed`) at it. Anything
/// else at a picked edge's end is no corner to solve, its faces left at the distance to grow
/// alone as they do without one (the caller's sewing says whether they still meet): a free side
/// (only the picked face's), a side three faces share, a neighbour with no pick ending there (not
/// picked, or picked at the side's other end), two untrimmed faces (their surfaces grown past
/// their boxes' sides meet as they are).
fn corners_of(b: &Brep, picks: &[Option<Pick>], trimmed: &[bool]) -> Result<Vec<Corner>> {
    let one = 10.0 * b.tolerance().max(1e-9);
    let trims = |i: usize| trimmed.get(i) == Some(&true);
    let mut out: Vec<Corner> = Vec::new();
    for (i, p) in picks.iter().enumerate() {
        let Some(p) = p else { continue };
        for &side in &p.sides {
            let (at, far) = shared_end(b, p.edge, side)?;
            if out
                .iter()
                .any(|c| c.side == side && (c.at - at).length() <= one)
            {
                continue;
            }
            let others: Vec<FaceId> = faces_of(b, side)?
                .into_iter()
                .filter(|&g| g != p.face)
                .collect();
            let [g] = others.as_slice() else {
                continue;
            };
            let mut j = None;
            for (n, q) in picks.iter().enumerate() {
                let Some(q) = q else { continue };
                if n == i || q.face != *g || !q.sides.contains(&side) {
                    continue;
                }
                if (shared_end(b, q.edge, side)?.0 - at).length() <= one {
                    j = Some(n);
                    break;
                }
            }
            let Some(j) = j else { continue };
            if !trims(i) && !trims(j) {
                continue;
            }
            out.push(Corner {
                side,
                at,
                far,
                a: i,
                b: j,
            });
        }
    }
    Ok(out)
}

/// Face `f` of `b` with its edge `e` moved `d` outward across it, as it grows alone: a plane's
/// trim grown in the plane ([`extend_trim`], the same for every continuation), a curved face's on
/// its surface continued as `how` says ([`extend_trim_on_surface`]).
fn grow(
    k: &mut Kernel,
    b: &Brep,
    f: FaceId,
    e: EdgeId,
    d: f64,
    how: Continuity,
) -> Result<TrimExtension> {
    if is_plane(b, f)? {
        extend_trim(k, b, f, e, d)
    } else {
        extend_trim_on_surface(k, b, f, e, d, how)
    }
}

/// How near a side's end must stay to the corner's vertex to be kept rather than lengthened,
/// for faces moved at least `distance`: ten of the tolerance, the constructor's own nearness,
/// or half the distance where that is less (a lengthened side's end moves on along it at least
/// as far as the edge moves: the distance over the sine of the angle they meet at), so a short
/// distance is read as a long one is.
fn kept_within(distance: f64, tol: f64) -> f64 {
    (10.0 * tol.max(1e-9)).min(0.5 * distance)
}

/// Where the grown trim `made` carries corner `c`'s side to: the side lengthened (its far end
/// kept, the other moved on to the corner), or kept, its end at the corner's vertex within
/// `near` ([`kept_within`]), with a piece carried on from that vertex to the corner. The side's
/// end at the corner is the end farther from its far end, and a piece carried on is an added
/// edge on that end's vertex.
fn corner_on(made: &TrimExtension, c: &Corner, near: f64) -> Result<Point3> {
    let Some(s) = made
        .edges
        .iter()
        .find(|&&(old, _)| old == c.side)
        .map(|&(_, new)| new)
    else {
        return Err(unsupported(
            "a grown trim that does not keep the side at a corner",
        ));
    };
    let [v0, v1] = made.brep.edge(s)?.vertices;
    let (p0, p1) = (made.brep.vertex(v0)?.point, made.brep.vertex(v1)?.point);
    let (end, at) = if (p0 - c.far).length() >= (p1 - c.far).length() {
        (v0, p0)
    } else {
        (v1, p1)
    };
    // lengthened: from its far end on past the corner's vertex (an added piece on its end is
    // the moved edge's, carried on to the side)
    if (at - c.at).length() > near {
        return Ok(at);
    }
    // kept: a piece carried on from the corner's vertex
    for &a in &made.added {
        let [a0, a1] = made.brep.edge(a)?.vertices;
        let other = if a0 == end {
            a1
        } else if a1 == end {
            a0
        } else {
            continue;
        };
        return Ok(made.brep.vertex(other)?.point);
    }
    Err(unsupported(
        "a grown trim that does not carry the side at a corner on",
    ))
}

/// Pick `p` moved on from distance `from.0` (its corner `from.1` on corner `c`'s side) until its
/// corner is `target` (farther along the side), within `meet`: the distance and the grown trim
/// there. A straight edge of a plane by its exact distance from the target
/// ([`through_distance`]); any other by the secant rule on how far along the side its corner
/// lies. `distance` is the one asked.
#[allow(clippy::too_many_arguments)]
fn reach(
    k: &mut Kernel,
    b: &Brep,
    p: &Pick,
    how: Continuity,
    c: &Corner,
    from: (f64, Point3),
    target: Point3,
    distance: f64,
    meet: f64,
) -> Result<(f64, TrimExtension)> {
    let tol = b.tolerance();
    let at_target = |made: &TrimExtension| -> Result<(Point3, f64)> {
        let w = corner_on(made, c, kept_within(distance, tol))?;
        Ok((w, (w - target).length()))
    };
    if p.straight && is_plane(b, p.face)? {
        let d = through_distance(k, b, p.face, p.edge, target)?;
        if d.is_nan() || d > STRETCH * distance {
            return Err(unsupported(SHALLOW));
        }
        let made = grow(k, b, p.face, p.edge, d, how)?;
        // the moved line passes through the target; its carried side must too
        if at_target(&made)?.1 > meet {
            return Err(unsupported(PARTS));
        }
        return Ok((d, made));
    }
    let want = (target - c.at).length();
    let (mut d0, w0) = from;
    let r0 = (w0 - c.at).length();
    // a carried side's corner moves along it at least as far as the edge moves (the distance
    // over the sine of the angle they meet at): one that moved less than half of that, or of the
    // tolerance, has not moved
    if r0.is_nan() || r0 <= 0.5 * d0.min(tol) {
        return Err(unsupported(
            "a face whose corner does not move along the side as its edge moves out",
        ));
    }
    let mut g0 = r0 - want;
    // the corner's distance along the side in proportion to the face's: exact where linear
    let mut d1 = d0 * want / r0;
    for _ in 0..STEPS {
        if !(d1.is_finite() && d1 > 0.0 && d1 <= STRETCH * distance) {
            return Err(unsupported(SHALLOW));
        }
        let made = grow(k, b, p.face, p.edge, d1, how)?;
        let (w1, apart) = at_target(&made)?;
        if apart <= meet {
            return Ok((d1, made));
        }
        let g1 = (w1 - c.at).length() - want;
        // as far along the side but elsewhere: the faces carry it differently
        if g1.abs() <= meet {
            return Err(unsupported(PARTS));
        }
        let slope = (g1 - g0) / (d1 - d0);
        if !(slope.is_finite() && slope > 0.0) {
            return Err(unsupported(
                "a face whose corner does not move along the side as its edge moves out",
            ));
        }
        (d0, g0) = (d1, g1);
        d1 -= g1 / slope;
    }
    Err(SolidError::NotConverged {
        operation: OP,
        iterations: STEPS,
    })
}

#[cfg(test)]
#[path = "corner_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
