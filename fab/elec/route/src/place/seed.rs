//! The constructive placer: parts go on one at a time, each where what already stands pulls it,
//! at the rotation that keeps its nets shortest, on the nearest legal spot.
//!
//! Order: a part whose pull stands goes next (a decoupling capacitor right after its IC, a `near`
//! end after the other). Otherwise a cluster's parts go on together: the next part is the one of
//! the current cluster most connected to what stands (by net weight), then the most connected
//! part of any cluster, ties by more connected pads, then `CompId`. A part keeps its side unless a
//! `side` intent names one; a part the circuit fixes to a spot keeps its pose. Its wanted point: its first pull that stands (its IC
//! power pin for a decoupling capacitor, a `near` end), else the weighted centre of its nets'
//! standing pins, else its cluster's standing parts, else the middle of the board. Each of the
//! four rotations takes `Free::nearest` of that point; the one with the least wirelength on the
//! part's nets (standing pins only) wins, ties by distance, then rotation. A part keeps its side.
//!
//! Edge slots: a part the circuit fixes to an edge alone (a block's: its connector) goes on
//! first, turned to face out across the edge (`edge_rotation`), flush against it, and slides
//! along it to where what stands pulls it, the edge's middle when nothing does. It then pulls the
//! rest like any part fixed to a spot. A part that finds no room (a
//! display that fills half the board, placed last) goes first on a second pass; the pass that
//! leaves the fewest parts without room wins.
//!
//! Intents over room: a `near` end takes the nearest spot within the intent's max once its other
//! end stands (spaced if one is, else packed), and only where none is, the nearest at all.
//!
//! Spacing: with `SeedOpts::halos` each part keeps its halo clear round its courtyard (two
//! neighbours' halos add up), and takes the nearest legal spot where none has room for them. A
//! decoupling capacitor keeps no halo and minds none, and it is part of its IC's body: it keeps
//! the offset from its IC that the packed placement gave it, the IC goes only where its capacitors
//! fit, and others keep the IC's halo clear of the whole body.
//!
//! By demand (`SeedOpts::demand`): rounds of seeding, each reading the routing demand map
//! (`congest`) of the round before. A part no pull holds goes to the quietest point of its optimal
//! region (`quiet`): two-pin parts on a long net (pull-ups, series resistors) step out of the
//! traffic their net shares with others, while an IC, whose many nets pin its region to a point,
//! stays. And each part keeps a halo for the tracks that overflow where it stands (`raise`): room
//! goes where the demand is, not to every part alike. A halo never shrinks, so the rounds cannot
//! cycle; they end when one does not lower the map's overflow, and the best is kept.
//!
//! Cost: O(n^2) to pick the order for n parts, plus four nearest searches per part. Each net keeps
//! the box of its standing pins, so a part's wirelength and pull cost O(its nets). A demand round
//! adds one map (O(nets x cells in their boxes + pads)) and, per part, O(cells in its region x
//! cells under it); the rounds are few, since each must lower an integer overflow.

use super::cluster::{clusters, Clusters, Pull};
use super::congest::{congestion, default_cell, pitch, CongestionMap};
use super::free::Free;
use super::{PNet, PinRef, PlaceProblem, Pose};
use fab_elec_board::placement::{body_at, pads_box};
use fab_elec_board::{Board, Placed};
use fab_elec_circuit::{Circuit, Edge, Intent, Target};
use fab_elec_parts::{Body3d, BodyPortKind};
use fab_elec_core::{Angle, BBox, CompId, ItemId, Nm, PadIx, Side, P};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedOpts {
    /// The lattice the nearest-spot search falls back to.
    pub grid: Nm,
    /// Room a part keeps clear round its courtyard for the tracks that pass it, by board item
    /// (`Free::with_halo`); empty packs parts as tight as legal. A decoupling capacitor keeps none
    /// of its own and counts as part of its IC: others keep the IC's halo clear of it too.
    pub halos: BTreeMap<ItemId, Nm>,
    /// Seed again in rounds by routing demand (quiet points and halos from the map of the round
    /// before), while each lowers the map's overflow.
    pub demand: bool,
}

impl Default for SeedOpts {
    fn default() -> Self {
        Self { grid: 50_000, halos: BTreeMap::new(), demand: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeedReport {
    /// Movables with no legal spot: they keep the pose they came with.
    pub unplaced: Vec<usize>,
    /// The inferred decoupling pairs as (capacitor, IC).
    pub decoupling: Vec<(CompId, CompId)>,
    /// The demand rounds kept after the first seeding (`SeedOpts::demand`).
    pub rounds: usize,
}

/// A seeding kept so far, as [`seed_watched`] tells it.
pub struct SeedRound<'a> {
    /// 0 for the first seeding, then each demand round kept.
    pub round: usize,
    /// One per movable: a legal spot, or for a part without room the pose it came with.
    pub poses: &'a [Pose],
    /// The movables without room.
    pub unplaced: &'a [usize],
    /// The demand map's overflow at these poses, with `SeedOpts::demand`.
    pub overflow: Option<i64>,
}

/// Place every movable of `problem` afresh into `poses` (one per movable; a pose's side is kept
/// unless a `side` intent names one, its point and rotation are not). Parts the circuit fixes to a
/// spot keep their pose; those it fixes to an edge (`edge_slots`) take one on it. Locked parts are
/// no movables.
pub fn seed(board: &Board, circuit: &Circuit, problem: &PlaceProblem, poses: &mut [Pose], opts: &SeedOpts) -> SeedReport {
    seed_watched(board, circuit, problem, poses, opts, &mut |_| true)
}

/// [`seed`], telling `watch` of the first seeding and of each demand round it keeps, for a job
/// that shows its progress. A `false` from `watch` ends the rounds there, keeping the poses it was
/// told of: a job stops between rounds, never inside one.
pub fn seed_watched(
    board: &Board, circuit: &Circuit, problem: &PlaceProblem, poses: &mut [Pose], opts: &SeedOpts,
    watch: &mut dyn FnMut(&SeedRound) -> bool,
) -> SeedReport {
    assert_eq!(poses.len(), problem.movables.len(), "one pose per movable");
    let found = clusters(board, circuit, problem);
    let comps = |t: &Target| match *t {
        Target::Comp(c) | Target::Pin(c, _) => vec![c],
        Target::Block(b) => circuit.block_comps(b),
    };
    let mut stays = BTreeSet::new();
    let mut sides = BTreeMap::new();
    for intent in &circuit.intents {
        match intent {
            Intent::Fixed { t, edge, at, .. } if edge.is_none() || at.is_some() => stays.extend(comps(t)),
            Intent::Side { t, side } => sides.extend(comps(t).into_iter().map(|c| (c, *side))),
            _ => {}
        }
    }
    let edges = edge_slots(board, circuit).into_iter().filter(|(comp, ..)| !stays.contains(comp)).filter_map(|(comp, edge, rot)| {
        let m = problem.movables.iter().position(|mv| mv.comp == comp)?;
        let part = board.placed_item(problem.movables[m].item)?;
        let side = sides.get(&comp).copied().unwrap_or(poses[m].side);
        let rot = rot.unwrap_or_else(|| edge_rotation(part, circuit.comps[comp.ix()].part.body.as_ref(), side, edge, poses[m].rot));
        Some((comp, (edge, rot)))
    }).collect();
    let intents = Intents { stays, sides, edges };
    // With spacing on, a decoupling capacitor is part of its IC's body: it keeps the offset from
    // its IC that the packed placement gave it, and the IC goes only where its capacitors fit.
    let mut bodies = Bodies::new();
    if !opts.halos.is_empty() || opts.demand {
        let mut packed = poses.to_vec();
        seed(board, circuit, problem, &mut packed, &SeedOpts { halos: BTreeMap::new(), demand: false, ..opts.clone() });
        let index = |c: CompId| problem.movables.iter().position(|m| m.comp == c);
        for &(cap, ic) in &found.decoupling {
            let (Some(c), Some(i)) = (index(cap), index(ic)) else { continue };
            let (pc, pi) = (packed[c], packed[i]);
            if pc.side != pi.side || intents.stays.contains(&ic) { continue }
            bodies.entry(i).or_default().push((c, pc.at.sub(pi.at).rotated(pi.rot.neg()), pc.rot.sub(pi.rot)));
        }
    }
    // A part that found no room goes first on the next pass, while that leaves fewer without room.
    let none = Bodies::new();
    let run = |map: Option<&CongestionMap>, halos: &BTreeMap<ItemId, Nm>| {
        let bodies = if halos.is_empty() { &none } else { &bodies };
        let mut first = Vec::new();
        let mut best: Option<(SeedReport, Vec<Pose>)> = None;
        loop {
            let mut trial = poses.to_vec();
            let report = pass(board, problem, &found, &intents, bodies, &first, &mut trial, opts.grid, halos, map);
            let new: Vec<usize> = report.unplaced.iter().copied().filter(|u| !first.contains(u)).collect();
            let done = report.unplaced.is_empty() || new.is_empty();
            if best.as_ref().is_none_or(|(b, _)| report.unplaced.len() < b.unplaced.len()) {
                best = Some((report, trial));
            }
            if done { break }
            first.extend(new);
        }
        best.expect("one pass ran")
    };
    let (mut report, mut trial) = run(None, &opts.halos);
    fn told<'a>(report: &'a SeedReport, trial: &'a [Pose], overflow: Option<i64>) -> SeedRound<'a> {
        SeedRound { round: report.rounds, poses: trial, unplaced: &report.unplaced, overflow }
    }
    // Each round seeds with the map of the round before, and is kept while it lowers the map's
    // overflow (a non-negative integer, so the rounds end) and leaves no more parts without room.
    if opts.demand {
        let (cell, pitch) = (default_cell(board), pitch(board));
        let mut map = congestion(board, problem, &trial, cell);
        let mut halos = opts.halos.clone();
        while watch(&told(&report, &trial, Some(map.over()))) {
            raise(board, problem, &trial, &map, pitch, &mut halos);
            let (next_report, next) = run(Some(&map), &halos);
            let next_map = congestion(board, problem, &next, cell);
            if next_map.over() >= map.over() || next_report.unplaced.len() > report.unplaced.len() { break }
            let rounds = report.rounds + 1;
            (report, trial, map) = (SeedReport { rounds, ..next_report }, next, next_map);
        }
    } else {
        watch(&told(&report, &trial, None));
    }
    poses.copy_from_slice(&trial);
    report
}

/// Each IC movable's decoupling capacitors that go on with it, as (movable, offset from the IC's
/// anchor at rotation zero, rotation relative to the IC's).
type Bodies = BTreeMap<usize, Vec<(usize, P, Angle)>>;

/// What the circuit says of where its parts go.
struct Intents {
    /// Parts that keep their pose: fixed to a spot.
    stays: BTreeSet<CompId>,
    /// Parts a `side` intent puts on a side.
    sides: BTreeMap<CompId, Side>,
    /// Parts fixed to an edge, with the rotation that faces them out across it.
    edges: BTreeMap<CompId, (Edge, Angle)>,
}

/// The parts the circuit's edge intents put on an edge, with the edge and the rotation the intent
/// names: the part an intent names, or of a block its parts with a plug port (its connectors),
/// else its part with the most pads. An intent that also names a spot fixes the part there.
pub(crate) fn edge_slots(board: &Board, circuit: &Circuit) -> Vec<(CompId, Edge, Option<Angle>)> {
    let plug = |c: CompId| circuit.comps[c.ix()].part.body.as_ref().is_some_and(|b| b.ports.iter().any(|p| p.kind == BodyPortKind::Plug));
    let mut slots = Vec::new();
    for intent in &circuit.intents {
        let Intent::Fixed { t, edge: Some(edge), at: None, rot } = intent else { continue };
        let parts = match *t {
            Target::Comp(c) | Target::Pin(c, _) => vec![c],
            Target::Block(b) => {
                let all = circuit.block_comps(b);
                let plugs: Vec<CompId> = all.iter().copied().filter(|&c| plug(c)).collect();
                if plugs.is_empty() {
                    all.into_iter().max_by_key(|&c| (board.placed_of(c).map_or(0, |p| p.footprint.pads.len()), std::cmp::Reverse(c))).into_iter().collect()
                } else {
                    plugs
                }
            }
        };
        slots.extend(parts.into_iter().map(|c| (c, *edge, *rot)));
    }
    slots
}

/// The rotation that faces a part out across `edge` on `side`: its plug port's direction out of
/// the board (within about 45 degrees), else its pads' box inward of its courtyard's; then the
/// courtyard shallowest across the edge (a header lies along it), then `start`, then the lower angle.
pub(crate) fn edge_rotation(part: &Placed, body: Option<&Body3d>, side: Side, edge: Edge, start: Angle) -> Angle {
    let (nx, ny): (i64, i64) = match edge { Edge::Left => (-1, 0), Edge::Right => (1, 0), Edge::Bottom => (0, -1), Edge::Top => (0, 1) };
    let out = |rot: Angle| body.map_or(f64::MIN, |b| b.ports.iter().filter(|p| p.kind == BodyPortKind::Plug).map(|p| {
        let d = b.offset.rotate(p.dir);
        let x = if side == Side::Bottom { -d[0] } else { d[0] };
        let (sin, cos) = rot.radians().sin_cos();
        (x * cos - d[1] * sin) * nx as f64 + (x * sin + d[1] * cos) * ny as f64
    }).fold(f64::MIN, f64::max));
    let rots = [Angle::ZERO, Angle::QUARTER, Angle::HALF, Angle::deg(270.0)];
    rots.into_iter().enumerate().max_by_key(|&(k, rot)| {
        let court = body_at(part, P::ZERO, rot, side, true).bbox();
        let pads = pads_box(part, rot, side);
        let (pc, cc) = (pads.center(), court.center());
        let inward = -(i64::from(pc.x - cc.x) * nx + i64::from(pc.y - cc.y) * ny);
        let depth = if nx != 0 { court.width() } else { court.height() };
        (out(rot) > 0.7, inward, -i64::from(depth), rot == start, std::cmp::Reverse(k))
    }).map_or(start, |(_, rot)| rot)
}

/// One constructive pass: the parts of `first` in that order, then the rest by pull.
#[allow(clippy::too_many_arguments)]
fn pass(
    board: &Board, problem: &PlaceProblem, found: &Clusters, intents: &Intents, bodies: &Bodies, first: &[usize], poses: &mut [Pose], grid: Nm,
    halos: &BTreeMap<ItemId, Nm>, map: Option<&CongestionMap>,
) -> SeedReport {
    let n = poses.len();
    let anchor: Vec<bool> = problem.movables.iter().map(|m| intents.stays.contains(&m.comp)).collect();
    // Anchors stand where `poses` has them (on their intent's side), not where the board does.
    let moving: BTreeSet<_> = problem.movables.iter().map(|m| m.item).collect();
    let mut free = Free::new(board, &moving, BTreeSet::new());
    let decap: BTreeSet<CompId> = found.decoupling.iter().map(|&(cap, _)| cap).collect();
    if !halos.is_empty() {
        let of_ic: BTreeMap<ItemId, ItemId> = found.decoupling.iter()
            .filter_map(|&(cap, ic)| Some((board.placed_of(cap)?.id, board.placed_of(ic)?.id))).collect();
        let halos = halos.clone();
        let body = of_ic.clone();
        free = free.with_halo(
            move |p: &Placed| halos.get(of_ic.get(&p.id).unwrap_or(&p.id)).copied().unwrap_or(0),
            move |p: &Placed| body.get(&p.id).copied().unwrap_or(p.id),
        );
    }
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
    // Parts fixed to an edge go first and slide along it to where what stands pulls them (the
    // edge's middle when nothing does): they are anchors the rest gathers round.
    for m in 0..n {
        let Some(&(edge, rot)) = intents.edges.get(&problem.movables[m].comp) else { continue };
        if placed[m] { continue }
        let side = intents.sides.get(&problem.movables[m].comp).copied().unwrap_or(poses[m].side);
        let (want, own) = want(problem, &found.pulls[m], &incident[m], &standing, &placed, poses, &found.of, m, middle);
        let want = own.map_or(want, |pad| want.sub(problem.movables[m].pad_at(pad, Pose { at: P::ZERO, rot, side })));
        let pose = Pose { at: want, rot, side };
        let item = problem.movables[m].item;
        match free.nearest_on_edge(item, pose, grid, edge).or_else(|| free.nearest(item, pose, grid)) {
            Some(at) => {
                placed[m] = true;
                stand(problem, &incident[m], &mut standing, &mut free, poses, m, Pose { at, ..pose });
            }
            None => report.unplaced.push(m),
        }
    }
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
        // A capacitor of an IC's body waits for its IC (it goes on with it, or after it when it
        // does not fit there).
        let held = |m: usize| bodies.iter().any(|(&i, members)| !placed[i] && !report.unplaced.contains(&i) && members.iter().any(|&(c, ..)| c == m));
        let open = |m: &usize| !placed[*m] && !report.unplaced.contains(m) && !held(*m);
        // A part whose pull stands (a decoupling capacitor once its IC does) goes next, before
        // anything else takes the room by its pin.
        let tied = |m: &usize| found.pulls[*m].iter().any(|(p, ..)| match *p {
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
        // A part no pull holds goes where the round before left the least traffic.
        let want = match map {
            Some(map) if !tied(&m) => quiet(board, map, problem, &incident[m], &standing, poses, m, want),
            _ => want,
        };
        // The `near` intents whose other end stands: each spot is judged against their max.
        let nears: Vec<(Pull, Option<PadIx>, Nm)> = found.pulls[m].iter().filter_map(|&(to, own, max)| {
            let stands = match to { Pull::Pad(PinRef::Fixed(_)) => true, Pull::Pad(PinRef::Mov(j, _)) | Pull::Part(j) => placed[j] };
            Some((to, own, max?)).filter(|_| stands)
        }).collect();
        let side = intents.sides.get(&problem.movables[m].comp).copied().unwrap_or(poses[m].side);
        let mut choice: Option<((i64, i128, usize), Pose)> = None;
        for (r, rot) in [Angle::ZERO, Angle::QUARTER, Angle::HALF, Angle::deg(270.0)].into_iter().enumerate() {
            // A pull on one of the part's pads wants that pad, not the anchor, at the point.
            let want = own.map_or(want, |pad| want.sub(problem.movables[m].pad_at(pad, Pose { at: P::ZERO, rot, side })));
            let (item, wanted) = (problem.movables[m].item, Pose { at: want, rot, side });
            let within = |at: P| nears.iter().all(|&(to, own, max)| near_gap(board, problem, poses, m, own, Pose { at, rot, side }, to) <= max);
            // The members of its body at the IC's anchor `at`.
            let members = |at: P| bodies.get(&m).into_iter().flatten().filter(|&&(c, ..)| !placed[c])
                .map(move |&(c, rel, drot)| (c, Pose { at: at.add(rel.rotated(rot)), rot: rot.add(drot), side }));
            // A decoupling capacitor sits by its pin whatever the spacing. A `near` end takes the
            // nearest spot within the intent's max, spaced if one is, else packed; an IC with a
            // body, the nearest where its capacitors fit too. Only where no spot is, the nearest
            // after all (the intent then shows as broken; spacing never leaves a part out).
            let at = if decap.contains(&problem.movables[m].comp) {
                (!nears.is_empty()).then(|| free.nearest_with(item, wanted, grid, &within)).flatten()
                    .or_else(|| free.nearest(item, wanted, grid))
            } else if bodies.contains_key(&m) || !nears.is_empty() {
                let fit = |at: P| within(at) && members(at).all(|(c, pose)| free.fits(problem.movables[c].item, pose));
                free.nearest_spaced_with(item, wanted, grid, &fit).or_else(|| free.nearest_spaced(item, wanted, grid))
            } else {
                free.nearest_spaced(item, wanted, grid)
            };
            let Some(at) = at else { continue };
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
                placed[m] = true;
                stand(problem, &incident[m], &mut standing, &mut free, poses, m, pose);
                // Its body's capacitors go on with it where they fit.
                let members: Vec<(usize, P, Angle)> = bodies.get(&m).into_iter().flatten().copied().filter(|&(c, ..)| !placed[c]).collect();
                for (c, rel, drot) in members {
                    let at = Pose { at: pose.at.add(rel.rotated(pose.rot)), rot: pose.rot.add(drot), side: pose.side };
                    if free.fits(problem.movables[c].item, at) {
                        placed[c] = true;
                        stand(problem, &incident[c], &mut standing, &mut free, poses, c, at);
                    }
                }
            }
            None => report.unplaced.push(m),
        }
    }
    report.unplaced.sort_unstable();
    report
}

/// Movable `m` goes on at `pose`: its pins stand, and it is an obstacle.
fn stand(problem: &PlaceProblem, incident: &[(usize, Vec<PadIx>)], standing: &mut [BBox], free: &mut Free<'_>, poses: &mut [Pose], m: usize, pose: Pose) {
    poses[m] = pose;
    for (i, own) in incident {
        standing[*i] = standing[*i].union(BBox::of_points(own.iter().map(|&pad| problem.movables[m].pad_at(pad, pose))));
    }
    free.put(problem.movables[m].item, pose);
}

/// How far apart a `near` intent's ends are with movable `m` at `pose`: from its own pad (its
/// courtyard's box when the intent names no pin) to the other end's pad or courtyard box.
fn near_gap(board: &Board, problem: &PlaceProblem, poses: &[Pose], m: usize, own: Option<PadIx>, pose: Pose, to: Pull) -> Nm {
    let court = |j: usize, pose: Pose| {
        let b = board.placed_item(problem.movables[j].item).map_or(BBox::EMPTY, |p| body_at(p, pose.at, pose.rot, pose.side, true).bbox());
        if b.is_empty() { BBox::point(pose.at) } else { b }
    };
    let a = own.map_or_else(|| court(m, pose), |pad| BBox::point(problem.movables[m].pad_at(pad, pose)));
    let b = match to {
        Pull::Pad(PinRef::Fixed(p)) => BBox::point(p),
        Pull::Pad(PinRef::Mov(j, pad)) => BBox::point(problem.movables[j].pad_at(pad, poses[j])),
        Pull::Part(j) => court(j, poses[j]),
    };
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0);
    f64::from(dx).hypot(f64::from(dy)).ceil() as Nm
}

/// The point movable `m` is pulled to by what stands, and its own pad that point is for, if any.
#[allow(clippy::too_many_arguments)]
fn want(
    problem: &PlaceProblem, pulls: &[(Pull, Option<PadIx>, Option<Nm>)], incident: &[(usize, Vec<PadIx>)], standing: &[BBox], placed: &[bool], poses: &[Pose],
    cluster: &[usize], m: usize, middle: P,
) -> (P, Option<PadIx>) {
    for &(pull, own, _) in pulls {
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

/// The quietest point of movable `m`'s optimal region by the round before's `map`. The region is,
/// per axis, the weighted median interval of its nets' standing bounds: anywhere in it the part
/// adds the least half-perimeter. Of each cell the region touches, its point nearest `old` is
/// judged by the demand in the cells under the part's courtyard there (by area), its own nets'
/// wire left out, or a part would flee its own wire; the least wins, ties by distance to `old`,
/// then row and column. A region within one cell (an IC's, pinned by its many nets) keeps `old`.
#[allow(clippy::too_many_arguments)]
fn quiet(board: &Board, map: &CongestionMap, problem: &PlaceProblem, incident: &[(usize, Vec<PadIx>)], standing: &[BBox], poses: &[Pose], m: usize, old: P) -> P {
    let (mut xs, mut ys, mut own) = (Vec::new(), Vec::new(), BTreeSet::new());
    for (i, _) in incident {
        let (net, b) = (&problem.nets[*i], standing[*i]);
        if net.weight == 0 || b.is_empty() { continue }
        let w = i128::from(net.weight / (PNet::UNIT_WEIGHT >> 16)).max(1);
        xs.extend([(b.min.x, w), (b.max.x, w)]);
        ys.extend([(b.min.y, w), (b.max.y, w)]);
        own.insert(net.net);
    }
    let median = |mut v: Vec<(Nm, i128)>| {
        v.sort_unstable();
        let total: i128 = v.iter().map(|e| e.1).sum();
        let half = |acc: &mut i128, e: &&(Nm, i128)| { *acc += e.1; 2 * *acc >= total };
        let (mut a, mut b) = (0, 0);
        let lo = v.iter().find(|e| half(&mut a, e)).map_or(0, |e| e.0);
        let hi = v.iter().rev().find(|e| half(&mut b, e)).map_or(0, |e| e.0);
        (lo, hi.max(lo))
    };
    if xs.is_empty() {
        return old;
    }
    let ((x0, x1), (y0, y1)) = (median(xs), median(ys));
    let region = BBox::new(P::new(x0, y0), P::new(x1, y1));
    let cells: Vec<usize> = map.cells_under(region).collect();
    if cells.len() < 2 {
        return old;
    }
    let court = board.placed_item(problem.movables[m].item)
        .map_or(BBox::EMPTY, |p| body_at(p, P::ZERO, poses[m].rot, poses[m].side, true).bbox());
    let court = if court.is_empty() { BBox::point(P::ZERO) } else { court };
    let load = |at: P| -> i128 {
        let b = BBox::new(court.min.add(at), court.max.add(at));
        map.cells_under(b).map(|i| {
            let c = map.cell_box(i);
            let dx = (i64::from(b.max.x.min(c.max.x)) - i64::from(b.min.x.max(c.min.x))).max(1);
            let dy = (i64::from(b.max.y.min(c.max.y)) - i64::from(b.min.y.max(c.min.y))).max(1);
            let mine: i64 = map.wire_in(i).iter().filter(|(n, _)| own.contains(n)).map(|e| e.1).sum();
            i128::from(map.demand[i] - mine) * i128::from(dx) * i128::from(dy)
        }).sum()
    };
    let pick = |v: Nm, lo: Nm, hi: Nm| v.clamp(lo, hi.max(lo));
    cells.into_iter().map(|i| {
        let c = map.cell_box(i);
        let at = P::new(pick(old.x, x0.max(c.min.x), x1.min(c.max.x)), pick(old.y, y0.max(c.min.y), y1.min(c.max.y)));
        ((load(at), at.dist2(old), i), at)
    }).min().map_or(old, |(_, at)| at)
}

/// Raise each part's halo for the tracks that overflow where it stands in `poses`: the pitch times
/// half the overflow, in tracks, of the worst cell of `map` its courtyard touches (half, as two
/// neighbours' halos add up: each overflowing track gets one pitch of room). A part fixed in place
/// keeps its spot, and its halo still keeps others off. A halo never shrinks.
fn raise(board: &Board, problem: &PlaceProblem, poses: &[Pose], map: &CongestionMap, pitch: Nm, halos: &mut BTreeMap<ItemId, Nm>) {
    let moved: BTreeMap<ItemId, Pose> = problem.movables.iter().zip(poses).map(|(m, &pose)| (m.item, pose)).collect();
    for p in &board.placed {
        let pose = moved.get(&p.id).copied().unwrap_or(Pose { at: p.at, rot: p.rot, side: p.side });
        let court = body_at(p, pose.at, pose.rot, pose.side, true).bbox();
        let worst = map.cells_under(court).map(|i| map.overflow(i)).max().unwrap_or(0);
        let halo = (i128::from(pitch) * i128::from(worst) / (2 * i128::from(map.cell))) as Nm;
        if halo > 0 {
            let h = halos.entry(p.id).or_insert(0);
            *h = (*h).max(halo);
        }
    }
}
