//! A face's loops walked from one anchor: each loop developed edge by edge, its closure proved.
//!
//! Each edge is developed from the pose the one before ends at; between two edges the walk
//! carries a stand, a point of the surface with its frame, along the parameter segment joining
//! the two vertices. A loop's own join within the loop's room joins; past the room but within the
//! target the level is short; past the target it is `VertexGap`. Only a hole's start, which is not
//! a join of the loop, is developed by a connector. A loop closes when
//! its developed end is proved to coincide with its start in point and heading; a loop round a
//! part of the surface that does not lie flat in one piece is `LoopOpen`.
//!
//! Upstream: none (not in SMLib).
//!
//! References: M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976), §4-4 (the
//! development of a curve: its speed and geodesic curvature), §5-6 (covering maps, the holonomy
//! of a loop); R. E. Moore, *Interval Analysis* (1966), for the enclosures.
//!
//! | Rust                  | Upstream |
//! |-----------------------|----------|
//! | [`Stand`]             | (none)   |
//! | [`WalkedLoop`]        | (none)   |
//! | [`WalkedFace`]        | (none)   |
//! | [`walk_face`]         | (none)   |
//!
//! Refusals ([`DevelopFailure`]): `NoLoops`, `NotFinite`, `NotSpline`, `OffSurface` as the edge
//! reads; `VertexGap` for a join past the target; `LoopOpen` for a loop that does not close;
//! `NotCertified` when the finest level misses the target; `Singular` for a join's piece that is still
//! unproved at `MAX_LEVEL` halvings. This walk does not prove that the surface is regular inside the face (a branch point
//! inside a loop winds twice and closes), nor that the flat loops do not cross: the region builder
//! checks those.
//!
//! Deviations: no upstream counterpart. No recursion. A loop's walk is a loop over its edges, and
//! each level of the walk runs the bounded level cuts of `edge::MAX_LEVEL`. A join's box that is
//! not proved whole is bisected on an explicit stack, each piece halved at most `edge::MAX_LEVEL`
//! times.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::series::V3;
use crate::develop::edge::{
    bound_sum, dot, mid_rad, read_edge, turn, vdiv, AtLevel, DevelopedEdge, EdgeOn, EndFrame, Pose,
    MAX_LEVEL,
};
use crate::develop::flat::Flat;
use crate::develop::inverse::refuse;
use crate::develop::patch::{patch, Unproved};
use crate::develop::segment::segment_inside;
use crate::develop::DevelopFailure;
use crate::eval::Curve2;
use crate::kernel::Kernel;
use crate::{Result, SolidError};

const OP: &str = "develop::walk";

/// Where a walk stands: the parameter point (homogeneous `[u w, v w, w]`), a space frame carried
/// to it, and the pose whose direction is the flat heading of `frame.tangent`. `slack` bounds how
/// far a unit tangent carried from the frame's own point to this one may differ from itself in space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// The parameter point, homogeneous.
    pub ctrl: [f64; 3],
    /// The space frame carried to the point.
    pub frame: EndFrame,
    /// How far a unit tangent carried to this point may differ from the frame's own, in space.
    pub slack: f64,
    /// The flat pose whose heading is the frame's tangent.
    pub pose: Pose,
}

/// A loop's edges developed in order; its developed end is proved within `closure` of its start.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkedLoop {
    /// The developed edges, in the loop's order.
    pub edges: Vec<DevelopedEdge>,
    /// The distance proved between the loop's developed end and its start.
    pub closure: f64,
}

/// A face's loops, all placed from `anchor`: the start of the first loop's first edge.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkedFace {
    /// The loops, in the face's order.
    pub loops: Vec<WalkedLoop>,
    /// The stand at the start of the first loop's first edge.
    pub anchor: Stand,
}

/// The first and last controls of a clamped pcurve and its parameter interval.
fn ends(c: &Curve2) -> Result<([[f64; 3]; 2], [f64; 2])> {
    let not_spline = || SolidError::develop(OP, DevelopFailure::NotSpline);
    let (knots, controls): (&[f64], Vec<[f64; 3]>) = match c {
        Curve2::Spline { knots, points } => (
            knots.as_slice(),
            points.iter().map(|&[x, y]| [x, y, 1.0]).collect(),
        ),
        Curve2::RationalSpline { knots, homogeneous } => (knots.as_slice(), homogeneous.clone()),
    };
    let n = controls.len();
    let p = knots.len().checked_sub(n + 1).ok_or_else(not_spline)?;
    let (Some(&k0), Some(&kp), Some(&kn), Some(&knp), Some(&first), Some(&last)) = (
        knots.first(),
        knots.get(p),
        knots.get(n),
        knots.get(n + p),
        controls.first(),
        controls.last(),
    ) else {
        return Err(not_spline());
    };
    if !(k0 == kp && kn == knp) {
        return Err(not_spline());
    }
    Ok(([first, last], [kp, kn]))
}

/// Whether two homogeneous points are one point, exactly: `a.x b.w == b.x a.w` and likewise `y`,
/// each product compared as its error-free pair.
fn same(a: [f64; 3], b: [f64; 3]) -> bool {
    let pair = |x: f64, w: f64| {
        let p = x * w;
        (p, x.mul_add(w, -p))
    };
    pair(a[0], b[2]) == pair(b[0], a[2]) && pair(a[1], b[2]) == pair(b[1], a[2])
}

/// The point of a homogeneous control, enclosed.
fn point(c: [f64; 3]) -> [Ivl; 2] {
    if c[2] == 1.0 {
        [Ivl::from(c[0]), Ivl::from(c[1])]
    } else {
        [
            Ivl::from(c[0]) / Ivl::from(c[2]),
            Ivl::from(c[1]) / Ivl::from(c[2]),
        ]
    }
}

fn radius(p: &Pose) -> f64 {
    mid_rad(p.point).1
}

/// The turn (cos, sin) from the stand's heading to the heading of the space tangent `b` at its point.
fn heading(stand: &Stand, b: V3<Ivl>) -> [Ivl; 2] {
    let len = dot(b, b).sqrt();
    let bh = vdiv(b, len);
    let s = stand.slack;
    let fuzz = |x: Ivl| x + Ivl::new(-s, s);
    let bh = V3 {
        x: fuzz(bh.x),
        y: fuzz(bh.y),
        z: fuzz(bh.z),
    };
    turn(stand.frame.tangent, bh, stand.frame.normal)
}

/// The largest span bound a stand's carry or a loop's chain has, and the parameter of its span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Worst {
    pub(crate) bound: f64,
    pub(crate) at: [f64; 2],
}

/// The larger of two worst spans.
fn worse(a: Option<Worst>, b: Option<Worst>) -> Option<Worst> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.bound > x.bound { y } else { x }),
        (x, None) => x,
        (None, y) => y,
    }
}

/// A carried stand, and the worst span of the connector it was developed by, if one was.
pub(crate) struct Carried {
    pub(crate) stand: Stand,
    pub(crate) worst: Option<Worst>,
}

/// A join carried: its stand, or the short outcome of a connector's span that its level does not
/// prove within target (the next level may cure it).
pub(crate) enum Carry {
    Joined(Carried),
    Short(SolidError),
}

impl Carry {
    /// The carried stand; a short level is its refusal.
    pub(crate) fn joined(self) -> Result<Carried> {
        match self {
            Self::Joined(c) => Ok(c),
            Self::Short(e) => Err(e),
        }
    }
}

/// A loop's edges read once, with the loop's index in its face.
struct ReadLoop<'a> {
    index: usize,
    edges: Vec<ReadEdge<'a>>,
}

/// An edge of a loop read once: its pcurve, its end controls and frames, its parameter interval.
struct ReadEdge<'a> {
    on: EdgeOn<'a>,
    controls: [[f64; 3]; 2],
    frames: [EndFrame; 2],
    interval: [f64; 2],
}

/// The room a join from `s` has: the target less the stand's radius. A join within it widens the
/// loop by at most that, so the loop stays within `target`. Not positive: the level is short.
fn room(s: &Stand, a: f64, target: f64) -> Result<f64> {
    let r = radius(&s.pose);
    let left = target - r;
    if !(left > 0.0) {
        return Err(SolidError::develop(
            OP,
            DevelopFailure::NotCertified {
                t: [a, a],
                bound: r,
                target,
            },
        ));
    }
    Ok(left)
}

/// How a carry joins its two points. A loop's own join is within its room, or the level is short
/// (a finer level widens the room), or the loop is refused (`VertexGap` past the target); a
/// connector develops the gap instead, for a hole's start (at a level) or the inverse's target
/// (`level` `None`, within `budget` of the radius).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Join {
    /// A loop's own join, before its edge `edge` (the loop's closing join is `edge` = its edge
    /// count) at the parameter `at` of that edge's start.
    Own {
        /// The loop's index in the face.
        loop_index: usize,
        /// The index of the edge the join lies before.
        edge: usize,
        /// The parameter of the edge's start.
        at: f64,
        /// The target the loop is proved within.
        target: f64,
    },
    /// A connector between two points not within the room.
    Connect {
        /// The level the connector is developed at, or `None` for the inverse's budget.
        level: Option<u32>,
    },
}

/// The flat run of a parameter segment: the bound of its flat length and the largest normal
/// curvature over its pieces.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// The bound of the flat length.
    len: f64,
    /// The largest magnitude of the normal curvature over the pieces.
    bend: f64,
}

/// The parameter length of the box joining `a` and `b`, rounded up.
fn box_len(a: [Ivl; 2], b: [Ivl; 2]) -> f64 {
    let du = b[0] - a[0];
    let dv = b[1] - a[1];
    (Ivl::from(du.mag()) * Ivl::from(du.mag()) + Ivl::from(dv.mag()) * Ivl::from(dv.mag()))
        .sqrt()
        .hi
}

/// Bounds the flat run of the parameter segment from `p` to `q`. The whole box is patched first;
/// an unproved box is bisected, each half patched in turn, up to `MAX_LEVEL` halvings. The flat
/// length is at most the stretch of each piece times its parameter length, summed. A piece still
/// unproved at that level is a singular point of the segment: its refusal is returned with the
/// piece's corner.
fn run_segment(
    flat: &Flat,
    depth: f64,
    p: [Ivl; 2],
    q: [Ivl; 2],
) -> Result<core::result::Result<Run, (Unproved, [f64; 2])>> {
    let mut stack = vec![(p, q, 0_u32)];
    let mut len = Ivl::from(0.0);
    let mut bend = 0.0_f64;
    while let Some((a, b, level)) = stack.pop() {
        let bx = [a[0].hull(b[0]), a[1].hull(b[1])];
        match patch(flat, depth, bx)? {
            Ok(pt) => {
                len = len + Ivl::from(pt.stretch) * Ivl::from(box_len(a, b));
                bend = bend.max(pt.bend);
            }
            Err(_) if level < MAX_LEVEL => {
                let m = [
                    (a[0] + b[0]) * Ivl::from(0.5),
                    (a[1] + b[1]) * Ivl::from(0.5),
                ];
                stack.push((m, b, level + 1));
                stack.push((a, m, level + 1));
            }
            Err(why) => return Ok(Err((why, [bx[0].lo, bx[1].lo]))),
        }
    }
    Ok(Ok(Run { len: len.hi, bend }))
}

/// The stand carried from `from` to the parameter point `to`, its point's radius grown by at most
/// `budget`. A connector is developed at `level` (`None`: within `budget` of the radius, as the
/// inverse takes it).
pub(crate) fn carry(
    k: &Kernel,
    flat: &Flat,
    depth: f64,
    from: &Stand,
    to: [f64; 3],
    budget: f64,
    join: Join,
) -> Result<Carry> {
    if same(from.ctrl, to) {
        return Ok(Carry::Joined(Carried {
            stand: Stand { ctrl: to, ..*from },
            worst: None,
        }));
    }
    let p = point(from.ctrl);
    let q = point(to);
    let run = run_segment(flat, depth, p, q)?;
    let l = match &run {
        Ok(r) => r.len,
        Err(_) => f64::INFINITY,
    };
    if let Ok(r) = &run {
        if l <= budget {
            let bend_slack = (Ivl::from(r.bend) * Ivl::from(l)).hi;
            let r = Ivl::new(-l, l);
            return Ok(Carry::Joined(Carried {
                stand: Stand {
                    ctrl: to,
                    frame: from.frame,
                    slack: bound_sum(&[from.slack, bend_slack]),
                    pose: Pose {
                        point: [from.pose.point[0] + r, from.pose.point[1] + r],
                        direction: from.pose.direction,
                    },
                },
                worst: None,
            }));
        }
    }
    let level = match join {
        Join::Own {
            loop_index,
            edge,
            at,
            target,
        } => {
            if let Err((why, t)) = run {
                return Err(refuse(why, t));
            }
            if l > target {
                return Err(SolidError::develop(
                    OP,
                    DevelopFailure::VertexGap {
                        loop_index,
                        edge,
                        gap: l,
                    },
                ));
            }
            return Ok(Carry::Short(SolidError::develop(
                OP,
                DevelopFailure::NotCertified {
                    t: [at, at],
                    bound: l,
                    target,
                },
            )));
        }
        Join::Connect { level } => level,
    };
    let connector = if from.ctrl[2] == 1.0 && to[2] == 1.0 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[from.ctrl[0], from.ctrl[1]], [to[0], to[1]]],
        }
    } else {
        Curve2::RationalSpline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![from.ctrl, to],
        }
    };
    let e = read_edge(k, flat, depth, &connector, [0.0, 1.0])?;
    let [j0, j1] = e.frames()?;
    let p1 = from.pose.turned(heading(from, j0.tangent));
    let (end, worst) = match level {
        None => (
            e.develop(k, &p1, bound_sum(&[radius(&from.pose), budget]))?
                .end,
            None,
        ),
        Some(l) => match e.develop_at(k, &p1, l)? {
            AtLevel::Proved { edge, at } => (
                edge.end,
                Some(Worst {
                    bound: edge.bound,
                    at,
                }),
            ),
            AtLevel::Unproved(err) => return Ok(Carry::Short(err)),
        },
    };
    Ok(Carry::Joined(Carried {
        stand: Stand {
            ctrl: to,
            frame: j1,
            slack: 0.0,
            pose: end,
        },
        worst,
    }))
}

/// A hole's start is reached along the straight parameter segment from the anchor, so the cells
/// its box touches must have a proved non-zero normal (`patch`): a singular or unproved cell
/// refuses the segment, with the box's corner as its parameter point.
fn regular_segment(flat: &Flat, depth: f64, from: [f64; 3], to: [f64; 3]) -> Result<()> {
    let p = point(from);
    let q = point(to);
    let bx = [p[0].hull(q[0]), p[1].hull(q[1])];
    match patch(flat, depth, bx)? {
        Ok(_) => Ok(()),
        Err(why) => Err(refuse(why, [bx[0].lo, bx[1].lo])),
    }
}

/// A loop's chain at one level: each edge developed from the pose the one before ends at, each
/// join carried at the same level, and the closing join back to the first edge.
fn chain_at(
    k: &Kernel,
    flat: &Flat,
    depth: f64,
    lp: &ReadLoop,
    anchor: &Stand,
    target: f64,
    level: u32,
) -> Result<LevelOutcome> {
    let Some(first_edge) = lp.edges.first() else {
        return Err(SolidError::develop(OP, DevelopFailure::NoLoops));
    };
    let mut s = *anchor;
    let mut worst = None;
    let mut developed = Vec::new();
    let mut first = None;
    for (edge, re) in lp.edges.iter().enumerate() {
        let join = if edge == 0 {
            Join::Connect { level: Some(level) }
        } else {
            Join::Own {
                loop_index: lp.index,
                edge,
                at: re.interval[0],
                target,
            }
        };
        let r = match room(&s, re.interval[0], target) {
            Ok(r) => r,
            Err(short) => return Ok(LevelOutcome::Short(short)),
        };
        let c = match carry(k, flat, depth, &s, re.controls[0], r, join)? {
            Carry::Joined(c) => c,
            Carry::Short(e) => return Ok(LevelOutcome::Short(e)),
        };
        worst = worse(worst, c.worst);
        s = c.stand;
        let pose = s.pose.turned(heading(&s, re.frames[0].tangent));
        if edge == 0 {
            first = Some(pose);
        }
        let de = match re.on.develop_at(k, &pose, level)? {
            AtLevel::Proved { edge, at } => {
                worst = worse(
                    worst,
                    Some(Worst {
                        bound: edge.bound,
                        at,
                    }),
                );
                edge
            }
            AtLevel::Unproved(e) => return Ok(LevelOutcome::Short(e)),
        };
        s = Stand {
            ctrl: re.controls[1],
            frame: re.frames[1],
            slack: 0.0,
            pose: de.end,
        };
        developed.push(de);
        k.check_cancelled(OP)?;
    }
    let Some(first) = first else {
        return Err(SolidError::develop(OP, DevelopFailure::NoLoops));
    };
    let r = match room(&s, first_edge.interval[0], target) {
        Ok(r) => r,
        Err(short) => return Ok(LevelOutcome::Short(short)),
    };
    let closing = Join::Own {
        loop_index: lp.index,
        edge: lp.edges.len(),
        at: first_edge.interval[0],
        target,
    };
    let c = match carry(k, flat, depth, &s, first_edge.controls[0], r, closing)? {
        Carry::Joined(c) => c,
        Carry::Short(e) => return Ok(LevelOutcome::Short(e)),
    };
    worst = worse(worst, c.worst);
    let close = c
        .stand
        .pose
        .turned(heading(&c.stand, first_edge.frames[0].tangent));
    Ok(LevelOutcome::Within(Chain {
        edges: developed,
        first,
        close,
        worst,
    }))
}

/// A loop's chain at one level: its chain if every span is within `target`, else the level's
/// short outcome (the worst span not within it, or the refusal that stopped the level).
#[derive(Debug)]
enum LevelOutcome {
    Within(Chain),
    Short(SolidError),
}

/// A loop's chain at the first level whose every span is within `target`. A short level goes on
/// to the next; any other refusal ends the walk at once, and the finest level's short outcome is
/// the loop's refusal.
fn develop_loop(
    k: &Kernel,
    flat: &Flat,
    depth: f64,
    lp: &ReadLoop,
    anchor: &Stand,
    target: f64,
) -> Result<Chain> {
    for level in 0..MAX_LEVEL {
        k.check_cancelled(OP)?;
        if let Ok(c) = settled(chain_at(k, flat, depth, lp, anchor, target, level)?, target) {
            return Ok(c);
        }
    }
    k.check_cancelled(OP)?;
    settled(
        chain_at(k, flat, depth, lp, anchor, target, MAX_LEVEL)?,
        target,
    )
}

/// The chain of a level if every span of it is within `target`; else the level's short outcome.
fn settled(outcome: LevelOutcome, target: f64) -> Result<Chain> {
    match outcome {
        LevelOutcome::Within(c) => match c.worst {
            Some(w) if w.bound > target => Err(SolidError::develop(
                OP,
                DevelopFailure::NotCertified {
                    t: w.at,
                    bound: w.bound,
                    target,
                },
            )),
            _ => Ok(c),
        },
        LevelOutcome::Short(e) => Err(e),
    }
}

/// A loop's chain: its developed edges, its first pose and its closing pose, and its worst span.
#[derive(Debug)]
struct Chain {
    edges: Vec<DevelopedEdge>,
    first: Pose,
    close: Pose,
    worst: Option<Worst>,
}

/// Every loop of a face on `flat` developed at `depth`. Each pcurve runs over its whole knot range
/// in its loop's direction; `start` is the pose of the first loop's first edge at its start. Each
/// loop is developed at the first cut level whose every span bound is within `target`; its
/// closure is tested only then.
///
/// # Errors
///
/// `NoLoops` for no loop or an empty one; `NotFinite` for a non-finite depth or pose or a target
/// not positive; `NotCertified` for the worst span of the finest level when it misses `target`
/// (a connector's span is in its own parameter `[0, 1]`); `LoopOpen` for a loop whose development
/// does not close; the refusals of the edges and carries otherwise.
pub fn walk_face(
    k: &Kernel,
    flat: &Flat,
    depth: f64,
    loops: &[Vec<Curve2>],
    start: &Pose,
    target: f64,
) -> Result<WalkedFace> {
    if loops.is_empty() || loops.iter().any(Vec::is_empty) {
        return Err(SolidError::develop(OP, DevelopFailure::NoLoops));
    }
    let finite_pose = start
        .point
        .iter()
        .chain(start.direction.iter())
        .all(|x| x.is_finite());
    if !(depth.is_finite() && target > 0.0 && finite_pose) {
        return Err(SolidError::develop(OP, DevelopFailure::NotFinite));
    }
    let mut read: Vec<ReadLoop> = Vec::new();
    for (index, lp) in loops.iter().enumerate() {
        let mut edges = Vec::new();
        for c in lp {
            let (controls, interval) = ends(c)?;
            let on = read_edge(k, flat, depth, c, interval)?;
            let frames = on.frames()?;
            edges.push(ReadEdge {
                on,
                controls,
                frames,
                interval,
            });
        }
        read.push(ReadLoop { index, edges });
    }
    let anchor = match read.first().and_then(|l| l.edges.first()) {
        Some(re) => Stand {
            ctrl: re.controls[0],
            frame: re.frames[0],
            slack: 0.0,
            pose: *start,
        },
        None => return Err(SolidError::develop(OP, DevelopFailure::NoLoops)),
    };
    for lp in read.iter().skip(1) {
        let Some(first) = lp.edges.first() else {
            return Err(SolidError::develop(OP, DevelopFailure::NoLoops));
        };
        regular_segment(flat, depth, anchor.ctrl, first.controls[0])?;
        let at = |c: [f64; 3]| [c[0] / c[2], c[1] / c[2]];
        segment_inside(loops, at(anchor.ctrl), at(first.controls[0]))?;
    }
    let mut placed = Vec::new();
    for lp in &read {
        let chain = develop_loop(k, flat, depth, lp, &anchor, target)?;
        let g = [
            chain.close.point[0] - chain.first.point[0],
            chain.close.point[1] - chain.first.point[1],
        ];
        let h = [
            chain.close.direction[0] - chain.first.direction[0],
            chain.close.direction[1] - chain.first.direction[1],
        ];
        let holds = |x: Ivl| x.lo <= 0.0 && 0.0 <= x.hi;
        if g.iter().chain(h.iter()).all(|&x| holds(x)) {
            let closure = (Ivl::from(g[0].mag()) * Ivl::from(g[0].mag())
                + Ivl::from(g[1].mag()) * Ivl::from(g[1].mag()))
            .sqrt()
            .hi;
            placed.push(WalkedLoop {
                edges: chain.edges,
                closure,
            });
        } else {
            let norm = |x: [Ivl; 2]| {
                (Ivl::from(x[0].mig()) * Ivl::from(x[0].mig())
                    + Ivl::from(x[1].mig()) * Ivl::from(x[1].mig()))
                .sqrt()
            };
            return Err(SolidError::develop(
                OP,
                DevelopFailure::LoopOpen {
                    index: lp.index,
                    gap: norm(g).lo.max(0.0),
                    turn: norm(h).lo.max(0.0),
                },
            ));
        }
    }
    Ok(WalkedFace {
        loops: placed,
        anchor,
    })
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
