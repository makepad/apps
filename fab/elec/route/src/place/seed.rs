//! The constructive placer: parts go on one at a time, each where what already stands pulls it,
//! at the rotation that keeps its nets shortest, on the nearest legal spot.
//!
//! Order: a part whose pull stands goes next (a decoupling capacitor right after its IC, a `near`
//! end after the other). Otherwise a cluster's parts go on together: the next part is the one of
//! the current cluster most connected to what stands (by net weight), then the most connected
//! part of any cluster, ties by more connected pads, then `CompId`. A part keeps its side unless a
//! `side` intent names one; a part the circuit fixes (to an edge or a spot) keeps its pose. Its wanted point: its first pull that stands (its IC
//! power pin for a decoupling capacitor, a `near` end), else the weighted centre of its nets'
//! standing pins, else its cluster's standing parts, else the middle of the board. Each of the
//! four rotations takes `Free::nearest` of that point; the one with the least wirelength on the
//! part's nets (standing pins only) wins, ties by distance, then rotation. A part keeps its side.
//! Parts fixed to an edge stay where they are and pull the rest. A part that finds no room (a
//! display that fills half the board, placed last) goes first on a second pass; the pass that
//! leaves the fewest parts without room wins.
//!
//! Cost: O(n^2) to pick the order for n parts, plus four nearest searches per part. Each net keeps
//! the box of its standing pins, so a part's wirelength and pull cost O(its nets).

use super::cluster::{clusters, Clusters, Pull};
use super::free::Free;
use super::{PNet, PinRef, PlaceProblem, Pose};
use fab_elec_board::Board;
use fab_elec_circuit::{Circuit, Intent, Target};
use fab_elec_core::{Angle, BBox, CompId, Nm, PadIx, Side, P};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedOpts {
    /// The lattice the nearest-spot search falls back to.
    pub grid: Nm,
}

impl Default for SeedOpts {
    fn default() -> Self {
        Self { grid: 50_000 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeedReport {
    /// Movables with no legal spot: they keep the pose they came with.
    pub unplaced: Vec<usize>,
    /// The inferred decoupling pairs as (capacitor, IC).
    pub decoupling: Vec<(CompId, CompId)>,
}

/// Place every movable of `problem` afresh into `poses` (one per movable; a pose's side is kept
/// unless a `side` intent names one, its point and rotation are not). Parts the circuit fixes (to
/// an edge, `Board::edge_parts`, or to a spot) keep their pose. Locked parts are no movables.
pub fn seed(board: &Board, circuit: &Circuit, problem: &PlaceProblem, poses: &mut [Pose], opts: &SeedOpts) -> SeedReport {
    assert_eq!(poses.len(), problem.movables.len(), "one pose per movable");
    let found = clusters(board, circuit, problem);
    let comps = |t: &Target| match *t {
        Target::Comp(c) | Target::Pin(c, _) => vec![c],
        Target::Block(b) => circuit.block_comps(b),
    };
    let mut stays: BTreeSet<CompId> = board.edge_parts.iter().copied().collect();
    let mut sides = BTreeMap::new();
    for intent in &circuit.intents {
        match intent {
            Intent::Fixed { t, .. } => stays.extend(comps(t)),
            Intent::Side { t, side } => sides.extend(comps(t).into_iter().map(|c| (c, *side))),
            _ => {}
        }
    }
    let intents = Intents { stays, sides };
    // A part that found no room goes first on the next pass, while that leaves fewer without room.
    let mut first = Vec::new();
    let mut best: Option<(SeedReport, Vec<Pose>)> = None;
    loop {
        let mut trial = poses.to_vec();
        let report = pass(board, problem, &found, &intents, &first, &mut trial, opts);
        let new: Vec<usize> = report.unplaced.iter().copied().filter(|u| !first.contains(u)).collect();
        let done = report.unplaced.is_empty() || new.is_empty();
        if best.as_ref().is_none_or(|(b, _)| report.unplaced.len() < b.unplaced.len()) {
            best = Some((report, trial));
        }
        if done { break }
        first.extend(new);
    }
    let (report, trial) = best.expect("one pass ran");
    poses.copy_from_slice(&trial);
    report
}

/// What the circuit says of where its parts go.
struct Intents {
    /// Parts that keep their pose: fixed to an edge or a spot.
    stays: BTreeSet<CompId>,
    /// Parts a `side` intent puts on a side.
    sides: BTreeMap<CompId, Side>,
}

/// One constructive pass: the parts of `first` in that order, then the rest by pull.
fn pass(board: &Board, problem: &PlaceProblem, found: &Clusters, intents: &Intents, first: &[usize], poses: &mut [Pose], opts: &SeedOpts) -> SeedReport {
    let n = poses.len();
    let anchor: Vec<bool> = problem.movables.iter().map(|m| intents.stays.contains(&m.comp)).collect();
    // Anchors stand where `poses` has them (on their intent's side), not where the board does.
    let moving: BTreeSet<_> = problem.movables.iter().map(|m| m.item).collect();
    let mut free = Free::new(board, &moving, BTreeSet::new());
    for (m, mv) in problem.movables.iter().enumerate().filter(|&(m, _)| anchor[m]) {
        poses[m].side = intents.sides.get(&mv.comp).copied().unwrap_or(poses[m].side);
        free.put(mv.item, poses[m]);
    }
    let mut placed = anchor.clone();

    // Each movable's nets, with its own pads on each.
    let mut incident: Vec<Vec<(usize, Vec<PadIx>)>> = vec![Vec::new(); n];
    for (i, net) in problem.nets.iter().enumerate() {
        for pin in &net.pins {
            let PinRef::Mov(m, pad) = *pin else { continue };
            match incident[m].last_mut() {
                Some((j, pads)) if *j == i => pads.push(pad),
                _ => incident[m].push((i, vec![pad])),
            }
        }
    }
    let middle = if board.outline.is_empty() {
        board.placed.iter().fold(BBox::EMPTY, |b, p| b.union(p.bbox())).center()
    } else {
        board.outline_bbox().center()
    };

    // Each net's standing pins, as their box: it only grows, as parts go on and never move.
    let mut standing: Vec<BBox> = problem.nets.iter().map(|net| BBox::of_points(net.pins.iter().filter_map(|pin| match *pin {
        PinRef::Fixed(p) => Some(p),
        PinRef::Mov(j, pad) => placed[j].then(|| problem.movables[j].pad_at(pad, poses[j])),
    }))).collect();

    let mut report = SeedReport { decoupling: found.decoupling.clone(), ..SeedReport::default() };
    let mut current = None;
    loop {
        // How strongly what stands holds movable m.
        let pull = |m: usize| -> i64 {
            incident[m].iter().filter(|(i, _)| !standing[*i].is_empty()).map(|(i, _)| problem.nets[*i].weight).sum()
        };
        let pads = |m: usize| incident[m].iter().map(|(_, p)| p.len()).sum::<usize>();
        let best = |pick: &mut dyn Iterator<Item = usize>| pick
            .map(|m| (pull(m), pads(m), std::cmp::Reverse(problem.movables[m].comp), m))
            .max().map(|t| t.3);
        let open = |m: &usize| !placed[*m] && !report.unplaced.contains(m);
        // A part whose pull stands (a decoupling capacitor once its IC does) goes next, before
        // anything else takes the room by its pin.
        let tied = |m: &usize| found.pulls[*m].iter().any(|(p, _)| match *p {
            Pull::Pad(PinRef::Fixed(_)) => true,
            Pull::Pad(PinRef::Mov(j, _)) | Pull::Part(j) => placed[j],
        });
        let next = first.iter().copied().find(open)
            .or_else(|| best(&mut (0..n).filter(open).filter(tied)))
            .or_else(|| current.and_then(|c| best(&mut (0..n).filter(open).filter(|&m| found.of[m] == c)))
            .or_else(|| best(&mut (0..n).filter(open))));
        let Some(m) = next else { break };
        current = Some(found.of[m]);

        let (want, own) = want(problem, &found.pulls[m], &incident[m], &standing, &placed, poses, &found.of, m, middle);
        let side = intents.sides.get(&problem.movables[m].comp).copied().unwrap_or(poses[m].side);
        let mut choice: Option<((i64, i128, usize), Pose)> = None;
        for (r, rot) in [Angle::ZERO, Angle::QUARTER, Angle::HALF, Angle::deg(270.0)].into_iter().enumerate() {
            // A pull on one of the part's pads wants that pad, not the anchor, at the point.
            let want = own.map_or(want, |pad| want.sub(problem.movables[m].pad_at(pad, Pose { at: P::ZERO, rot, side })));
            let Some(at) = free.nearest(problem.movables[m].item, Pose { at: want, rot, side }, opts.grid) else { continue };
            let pose = Pose { at, rot, side };
            let length: i64 = incident[m].iter().map(|(i, own)| {
                let mine = BBox::of_points(own.iter().map(|&pad| problem.movables[m].pad_at(pad, pose)));
                problem.nets[*i].wirelength(standing[*i].union(mine))
            }).sum();
            let key = (length, at.dist2(want), r);
            if choice.as_ref().is_none_or(|(k, _)| key < *k) {
                choice = Some((key, pose));
            }
        }
        match choice {
            Some((_, pose)) => {
                poses[m] = pose;
                placed[m] = true;
                for (i, own) in &incident[m] {
                    standing[*i] = standing[*i].union(BBox::of_points(own.iter().map(|&pad| problem.movables[m].pad_at(pad, pose))));
                }
                free.put(problem.movables[m].item, pose);
            }
            None => report.unplaced.push(m),
        }
    }
    report.unplaced.sort_unstable();
    report
}

/// The point movable `m` is pulled to by what stands, and its own pad that point is for, if any.
#[allow(clippy::too_many_arguments)]
fn want(
    problem: &PlaceProblem, pulls: &[(Pull, Option<PadIx>)], incident: &[(usize, Vec<PadIx>)], standing: &[BBox], placed: &[bool], poses: &[Pose],
    cluster: &[usize], m: usize, middle: P,
) -> (P, Option<PadIx>) {
    for &(pull, own) in pulls {
        match pull {
            Pull::Pad(PinRef::Fixed(p)) => return (p, own),
            Pull::Pad(PinRef::Mov(j, pad)) if placed[j] => return (problem.movables[j].pad_at(pad, poses[j]), own),
            Pull::Part(j) if placed[j] => return (poses[j].at, own),
            _ => {}
        }
    }
    // The weighted centre of each net's standing pins.
    let (mut sx, mut sy, mut sw) = (0i128, 0i128, 0i128);
    for (i, _) in incident {
        let net = &problem.nets[*i];
        if net.weight == 0 || standing[*i].is_empty() { continue }
        let c = standing[*i].center();
        let w = i128::from(net.weight / (PNet::UNIT_WEIGHT >> 16)).max(1);
        sx += i128::from(c.x) * w;
        sy += i128::from(c.y) * w;
        sw += w;
    }
    if sw > 0 {
        return (P::new((sx / sw) as Nm, (sy / sw) as Nm), None);
    }
    let mates: Vec<P> = (0..placed.len()).filter(|&j| j != m && placed[j] && cluster[j] == cluster[m]).map(|j| poses[j].at).collect();
    if !mates.is_empty() {
        return (BBox::of_points(mates.into_iter()).center(), None);
    }
    (middle, None)
}
