//! Open chains of segments closed along the boundary loops of a planar region: the plain 2D maths
//! of a cut whose outline runs out through the edge of the material (a notch from the edge, a slot
//! from a hole). The cut's walls give pieces of its outline that start and end on the region's
//! boundary; [`close_chains`] puts each end onto the boundary, and joins each chain to the next
//! one's start by the boundary between them, so that every chain ends up in a closed loop.
//!
//! | Function | What it gives |
//! |---|---|
//! | [`close_chains`] | the closed loops of some open chains, and where their ends landed on the boundary |
//! | [`orient_open_chain`] | a chain turned to have the cut's hole on its left, and a point of the hole beside it |
//!
//! The boundary is walked in one direction: an outer loop anticlockwise, a hole clockwise, which
//! is the way that keeps the material on the left. A chain has the cut's hole on its left, so
//! it runs the same way round its hole as the boundary runs round its material: the loop it closes
//! is the hole's, anticlockwise. A chain closed the other way would be closed round the material,
//! and holds none of its probe points ([`OpenChain::probe`]): that is how it is caught.

use cad_values::{Loop2, Region2, Seg2, Vec2};

use crate::profile::{Loop2Geom as _, Seg2Geom as _};
use crate::vec_geom::Vec2Geom as _;

/// How near a parameter of a segment must come to 0 or 1 to be its end, and how short a piece of
/// one is no piece: rounding only.
const FLUSH: f64 = 1e-12;

/// An open chain of segments to close along a region's boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenChain {
    /// The segments, each starting where the one before ends, in the chain's own direction: the
    /// hole on its left, as an anticlockwise loop has it.
    pub segs: Vec<Seg2>,
    /// A point of the hole beside the chain, which the loop closing the chain must hold.
    pub probe: Vec2,
}

/// Why [`close_chains`] refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainsRefused {
    /// A chain with no segment, or a region with no boundary to close along.
    NothingToClose,
    /// A chain's end is further than the largest snap from every boundary loop.
    EndTooFar,
    /// A boundary loop holds an odd number of chain ends: a chain runs from one loop to another,
    /// or an end has no partner.
    EndsUnpaired,
    /// Walking the boundary on from a chain's end reaches the end of another chain before the
    /// start of one.
    EndFollowsEnd,
    /// Closing the chains comes back to a chain already closed, or leaves one with nothing to
    /// follow it.
    NoLoop,
    /// A closed loop does not hold its chain's probe point: it was closed round the material
    /// instead of the hole.
    ProbeOutside,
}

impl std::fmt::Display for ChainsRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NothingToClose => "no chain or no boundary to close it along",
            Self::EndTooFar => "a chain's end is too far from the boundary",
            Self::EndsUnpaired => "a boundary loop holds an odd number of chain ends",
            Self::EndFollowsEnd => "a chain's end is followed by an end, not a start",
            Self::NoLoop => "the chains do not close into loops",
            Self::ProbeOutside => "a chain was closed round the material",
        })
    }
}

impl std::error::Error for ChainsRefused {}

/// The chains closed: the loops, and the ends of each chain on the boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct ClosedChains {
    /// The closed loops, anticlockwise: each starts at the first not yet used chain, then goes
    /// along the boundary to the start of the next chain, and so on round to the first again.
    pub loops: Vec<Loop2>,
    /// For each chain, in the order given: where its start and its end lie on the boundary.
    pub ends: Vec<[Vec2; 2]>,
}

/// Where a chain end meets the boundary: the loop, the segment and the parameter on it (a
/// parameter of 1 is the start of the next segment), and the point.
#[derive(Clone, Copy)]
struct Foot {
    lp: usize,
    seg: usize,
    t: f64,
    at: Vec2,
}

/// A chain's end on a boundary loop.
#[derive(Clone, Copy)]
struct Hit {
    pos: (usize, f64),
    is_start: bool,
    chain: usize,
}

/// The boundary loops of `outline` in the way that keeps the material on the left: each outer
/// loop anticlockwise, then its holes clockwise.
fn boundary_loops(outline: &[Region2]) -> Vec<Vec<Seg2>> {
    let mut out = Vec::new();
    for region in outline {
        out.push(region.outer.ccw().segs);
        for hole in &region.holes {
            out.push(hole.ccw().reversed().segs);
        }
    }
    out
}

/// The part of `seg` from parameter `t0` to `t1`, none when that is no length.
fn trim_seg(seg: &Seg2, t0: f64, t1: f64) -> Option<Seg2> {
    if t1 - t0 <= FLUSH || (t1 - t0).is_nan() {
        return None;
    }
    let out = seg.part(t0, t1);
    (out.length() > FLUSH).then_some(out)
}

/// The nearest point of the boundary loops to `pt`, none further than `max_snap`.
fn project(loops: &[Vec<Seg2>], pt: Vec2, max_snap: f64) -> Result<Foot, ChainsRefused> {
    let mut best: Option<(f64, Foot)> = None;
    for (lp, segs) in loops.iter().enumerate() {
        for (seg, s) in segs.iter().enumerate() {
            let t = s.closest_param(pt).clamp(0.0, 1.0);
            let at = s.point_at(t);
            let d = at.dist(pt);
            if best.as_ref().is_none_or(|(b, _)| d < *b) {
                best = Some((d, Foot { lp, seg, t, at }));
            }
        }
    }
    let (d, foot) = best.ok_or(ChainsRefused::NothingToClose)?;
    if d.is_nan() || d > max_snap {
        return Err(ChainsRefused::EndTooFar);
    }
    // The end of a segment is the start of the next one.
    let n = loops.get(foot.lp).map_or(1, Vec::len).max(1);
    let (seg, t) = if foot.t >= 1.0 - FLUSH {
        ((foot.seg + 1) % n, 0.0)
    } else if foot.t <= FLUSH {
        (foot.seg, 0.0)
    } else {
        (foot.seg, foot.t)
    };
    Ok(Foot { seg, t, ..foot })
}

/// Move the start (`start`) or the end of `segs` onto `proj`: a line's end is moved, any other
/// segment keeps its own and gets a line to `proj`.
fn snap_chain_end(segs: &mut Vec<Seg2>, proj: Vec2, start: bool) {
    let cur = if start {
        segs.first().map(Seg2::start)
    } else {
        segs.last().map(Seg2::end)
    };
    let Some(cur) = cur else { return };
    if cur.dist(proj) <= FLUSH {
        return;
    }
    if start {
        if let Some(Seg2::Line { a, .. }) = segs.first_mut() {
            *a = proj;
        } else {
            segs.insert(0, Seg2::Line { a: proj, b: cur });
        }
    } else if let Some(Seg2::Line { b, .. }) = segs.last_mut() {
        *b = proj;
    } else {
        segs.push(Seg2::Line { a: cur, b: proj });
    }
}

/// The pieces of the directed loop `loop_segs` walking forward from `(si, t0)` to `(ei, t1)`
/// (a segment and a parameter on it); all the way round when `(ei, t1)` is not ahead of
/// `(si, t0)` on its own segment.
fn boundary_arc(loop_segs: &[Seg2], (si, t0): (usize, f64), (ei, t1): (usize, f64)) -> Vec<Seg2> {
    let n = loop_segs.len();
    if n == 0 || (si == ei && (t1 - t0).abs() <= FLUSH) {
        return Vec::new();
    }
    if si == ei && t1 > t0 {
        return loop_segs
            .get(si)
            .and_then(|s| trim_seg(s, t0, t1))
            .into_iter()
            .collect();
    }
    let mut out: Vec<Seg2> = loop_segs
        .get(si)
        .and_then(|s| trim_seg(s, t0, 1.0))
        .into_iter()
        .collect();
    for k in 1..n {
        let idx = (si + k) % n;
        if idx == ei {
            break;
        }
        out.extend(loop_segs.get(idx).copied());
    }
    out.extend(loop_segs.get(ei).and_then(|s| trim_seg(s, 0.0, t1)));
    out
}

/// Close `chains` along the boundary loops of `outline` (a region's outer loops and their holes).
///
/// Each chain's start and end is put onto the nearest boundary loop, no further than `max_snap`
/// from it (the chain's own end is moved there: a line's end is moved, another kind of segment
/// gets a line on). Each loop's chain ends, in the order the loop runs, must alternate an end and
/// the start of the next chain: from each end the boundary is followed forward (an outer loop
/// anticlockwise, a hole clockwise) to that start, and the chains and the stretches of boundary
/// between them make the closed loops. Each loop must hold the probe point ([`OpenChain::probe`])
/// of each of its chains, else it was closed round the material instead of the hole.
///
/// # Errors
/// [`ChainsRefused`]: a chain with no segment or an outline with no loop, an end too far from
/// the boundary, an odd number of ends on a loop (a chain between two loops, say), an end
/// followed by an end, or a closed loop that does not hold its probe point.
pub fn close_chains(
    chains: &[OpenChain],
    outline: &[Region2],
    max_snap: f64,
) -> Result<ClosedChains, ChainsRefused> {
    let loops = boundary_loops(outline);
    let mut snapped: Vec<Vec<Seg2>> = chains.iter().map(|c| c.segs.clone()).collect();
    let mut ends: Vec<[Vec2; 2]> = Vec::with_capacity(chains.len());
    let mut per_loop: Vec<Vec<Hit>> = vec![Vec::new(); loops.len()];
    for (chain, segs) in snapped.iter_mut().enumerate() {
        let (Some(p0), Some(p1)) = (segs.first().map(Seg2::start), segs.last().map(Seg2::end))
        else {
            return Err(ChainsRefused::NothingToClose);
        };
        let (f0, f1) = (
            project(&loops, p0, max_snap)?,
            project(&loops, p1, max_snap)?,
        );
        snap_chain_end(segs, f0.at, true);
        snap_chain_end(segs, f1.at, false);
        ends.push([f0.at, f1.at]);
        for (foot, is_start) in [(f0, true), (f1, false)] {
            per_loop
                .get_mut(foot.lp)
                .ok_or(ChainsRefused::NothingToClose)?
                .push(Hit {
                    pos: (foot.seg, foot.t),
                    is_start,
                    chain,
                });
        }
    }

    for hits in &mut per_loop {
        if !hits.len().is_multiple_of(2) {
            return Err(ChainsRefused::EndsUnpaired);
        }
        hits.sort_by(|a, b| {
            a.pos
                .0
                .cmp(&b.pos.0)
                .then_with(|| a.pos.1.total_cmp(&b.pos.1))
                .then_with(|| a.is_start.cmp(&b.is_start))
        });
    }

    // After each chain: the chain that follows it along the boundary, and the boundary between.
    let mut next_after: Vec<Option<(usize, Vec<Seg2>)>> = vec![None; chains.len()];
    for (hits, loop_segs) in per_loop.iter().zip(&loops) {
        for (idx, hit) in hits.iter().enumerate() {
            if hit.is_start {
                continue;
            }
            let next = hits
                .get((idx + 1) % hits.len())
                .ok_or(ChainsRefused::NoLoop)?;
            if !next.is_start {
                return Err(ChainsRefused::EndFollowsEnd);
            }
            let arc = boundary_arc(loop_segs, hit.pos, next.pos);
            if let Some(slot) = next_after.get_mut(hit.chain) {
                *slot = Some((next.chain, arc));
            }
        }
    }

    let mut used = vec![false; chains.len()];
    let mut closed_loops = Vec::new();
    for first in 0..chains.len() {
        if used.get(first) != Some(&false) {
            continue;
        }
        let (mut segs, mut members, mut cur) = (Vec::new(), Vec::new(), first);
        loop {
            match used.get_mut(cur) {
                Some(u) if !*u => *u = true,
                _ => return Err(ChainsRefused::NoLoop),
            }
            members.push(cur);
            segs.extend(snapped.get(cur).into_iter().flatten().copied());
            let Some((next, arc)) = next_after.get(cur).and_then(Option::as_ref) else {
                return Err(ChainsRefused::NoLoop);
            };
            segs.extend(arc.iter().copied());
            cur = *next;
            if cur == first {
                break;
            }
        }
        let closed = Loop2 { segs };
        let holds_probes = members
            .iter()
            .all(|&m| chains.get(m).is_some_and(|c| closed.contains(c.probe)));
        if !holds_probes {
            return Err(ChainsRefused::ProbeOutside);
        }
        closed_loops.push(closed);
    }
    Ok(ClosedChains {
        loops: closed_loops,
        ends,
    })
}

/// Why [`orient_open_chain`] refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrientRefused {
    /// The chain has no segment.
    NoChain,
    /// No step moved a point of the walls far enough, or none ended clear of the chain and of its
    /// ends: there is no point of the hole to tell the side by.
    NoProbe,
    /// The probe point lies on the chain's own line: it tells no side.
    NoSide,
}

impl std::fmt::Display for OrientRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoChain => "the chain has no segment",
            Self::NoProbe => "no point of the hole lies clear of the chain",
            Self::NoSide => "the chain's side of the hole cannot be told",
        })
    }
}

impl std::error::Error for OrientRefused {}

/// Turn `segs`, an open chain, so that the hole lies on its left (as an anticlockwise loop has its
/// inside), and give a point of the hole beside it, the chain's probe point for [`close_chains`].
///
/// `steps` are points of the chain's walls and where a step of `step` along the wall's normal into
/// the hole puts them, both read in the chart the chain is drawn in: `[from, to]`. A step that
/// moved its point by no more than a thousandth of `step` is left out. Of the others the probe is
/// the `to` farthest clear of the chain and of its two ends, the first of equals, and it must be
/// clear of them by more than a thousandth of `step`. The side the probe lies on is read from the
/// chain's nearest segment: the turn from a short chord of it, round its closest point, to the
/// probe. The chain is reversed, segment order and each segment, when that turn is clockwise.
///
/// # Errors
/// [`OrientRefused`]: a chain with no segment, no step that gives a probe clear of the chain, or a
/// probe on the line of the chain's nearest chord.
pub fn orient_open_chain(
    segs: &mut Vec<Seg2>,
    steps: &[[Vec2; 2]],
    step: f64,
) -> Result<Vec2, OrientRefused> {
    let (Some(end0), Some(end1)) = (segs.first().map(Seg2::start), segs.last().map(Seg2::end))
    else {
        return Err(OrientRefused::NoChain);
    };
    let least = step * 1e-3;
    let mut best: Option<(f64, Vec2)> = None;
    for &[from, to] in steps {
        let moved = from.dist(to);
        if moved.is_nan() || moved <= least {
            continue;
        }
        let clear = segs
            .iter()
            .map(|s| s.point_at(s.closest_param(to).clamp(0.0, 1.0)).dist(to))
            .fold(f64::INFINITY, f64::min);
        let score = clear.min(end0.dist(to)).min(end1.dist(to));
        if best.is_none_or(|(m, _)| score > m) {
            best = Some((score, to));
        }
    }
    let Some((score, probe)) = best.filter(|(m, _)| *m > least) else {
        return Err(OrientRefused::NoProbe);
    };
    let nearest = segs
        .iter()
        .map(|s| (s, s.closest_param(probe).clamp(0.0, 1.0)))
        .min_by(|(s, t), (z, u)| {
            s.point_at(*t)
                .dist(probe)
                .total_cmp(&z.point_at(*u).dist(probe))
        });
    let Some((s, t)) = nearest else {
        return Err(OrientRefused::NoChain);
    };
    let turn = Loop2::polygon(&[
        s.point_at((t - 1e-3).max(0.0)),
        s.point_at((t + 1e-3).min(1.0)),
        probe,
    ])
    .signed_area();
    if turn.abs() <= score * 1e-12 {
        return Err(OrientRefused::NoSide);
    }
    if turn < 0.0 {
        *segs = segs.iter().rev().map(Seg2::reversed).collect();
    }
    Ok(probe)
}

#[cfg(test)]
#[path = "loop_close_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
