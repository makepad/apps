//! `elec.place`'s job (`PlaceMode::Place`), on a pool thread. The parts the job brings are added
//! to a copy of the base board, every part in scope is seeded by routing demand
//! (`seed_watched`), and each seeding kept becomes a proposal: the brought parts' adds, the pose
//! fields of the parts that moved, the removal of their nets' solved, unlocked tracks and vias (a
//! part placed again voids the routes the router laid for it; the router lays them again, while
//! authored copper, locked copper and pours stay), and the reference labels near them arranged
//! again as a drop arranges them (`arrange_references`). The first seeding is offered as soon as it
//! stands, each demand round kept replaces it, and the last is offered again as final. A cancel
//! ends the rounds at the next one and the final is the last offered: every offer is legal.
//!
//! Cost: one board clone with the brought parts added, the problem's build and the seed's own (see
//! `seed`); each offer adds O(movables + tracks + vias) for its ops, O(pins) for its wirelength,
//! and one more board clone with the ops applied for the label pass near the parts it moved.

use super::{seed_watched, Cost, PlaceProblem, Pose, SeedOpts, SeedRound};
use crate::progress::{JobPhase, Progress};
use crate::request::PlaceJob;
use crate::solution::PlaceMetrics;
use fab_elec_board::text::{arrange_references, LABEL_NEAR};
use fab_elec_board::{Board, BoardOp, Field, Item, Origin, Placed};
use fab_elec_core::NetId;
use std::collections::BTreeSet;
use std::sync::Arc;

/// One proposal of a place job: its ops against the base and its metrics.
#[derive(Debug)]
pub(crate) struct PlaceOffer {
    pub ops: Vec<BoardOp>,
    pub metrics: PlaceMetrics,
}

/// Run `job` on `base` (the unit's committed board), handing each proposal to `offer` with its
/// step (the seeding's round) and whether it is the final one. The brought parts take ids from the
/// base's `next_item` on, and one the base already places is left out: the host made them on the
/// design as it resolved the call, and the base is the committed board when the job starts. `Err`
/// when a brought part still cannot go on the base; nothing is offered then.
pub(crate) fn run(
    base: &Board, job: &PlaceJob, progress: &Progress, offer: &mut dyn FnMut(u32, Arc<PlaceOffer>, bool),
) -> Result<(), String> {
    let mut board = base.clone();
    let mut add = Vec::with_capacity(job.add.len());
    for part in job.add.iter().filter(|p| base.placed_of(p.comp).is_none()) {
        let mut part = part.clone();
        part.id = board.alloc_id();
        board.apply(&BoardOp::Add(Item::Placed(part.clone())))
            .map_err(|why| format!("{} cannot go on the board: {why}", part.refdes))?;
        add.push(part);
    }
    let problem = PlaceProblem::new(&board, &job.scope);
    let start: Vec<Pose> = problem.movables.iter().map(|m| m.start).collect();
    progress.set_total(problem.movables.len() as u32);
    progress.set_phase(JobPhase::Seed { round: 0 });
    let mut poses = start.clone();
    let mut kept: Option<(u32, Arc<PlaceOffer>)> = None;
    let opts = SeedOpts { demand: true, ..SeedOpts::default() };
    seed_watched(&board, &job.circuit, &problem, &mut poses, &opts, &mut |round| {
        let made = Arc::new(proposal(base, &add, &problem, &start, round));
        let step = round.round as u32;
        progress.set_placed(made.metrics.placed, made.metrics.no_room.len() as u32);
        offer(step, made.clone(), false);
        kept = Some((step, made));
        progress.set_phase(JobPhase::Seed { round: step + 1 });
        !progress.cancelled()
    });
    let (step, last) = kept.expect("the seed tells of its first seeding");
    offer(step, last, true);
    Ok(())
}

/// The ops and metrics of one seeding kept: the brought parts first (each on its spot, or without
/// room where the host put it, in the row under the board), then the pose fields of each part
/// that moved, then the solved, unlocked tracks and vias of the nets those parts have, then the reference
/// labels within `LABEL_NEAR` of the parts placed.
fn proposal(base: &Board, add: &[Placed], problem: &PlaceProblem, start: &[Pose], round: &SeedRound) -> PlaceOffer {
    let no_room: BTreeSet<usize> = round.unplaced.iter().copied().collect();
    let movable = |id| problem.movables.iter().position(|m| m.item == id);
    let mut ops = Vec::with_capacity(add.len());
    for part in add {
        let mut part = part.clone();
        if let Some(m) = movable(part.id).filter(|m| !no_room.contains(m)) {
            let pose = round.poses[m];
            (part.at, part.rot, part.side) = (pose.at, pose.rot, pose.side);
        }
        ops.push(BoardOp::Add(Item::Placed(part)));
    }
    let mut nets: BTreeSet<NetId> = BTreeSet::new();
    let mut moved: Vec<_> = add.iter().map(|p| p.id).collect();
    for (m, (from, to)) in start.iter().zip(round.poses).enumerate() {
        let item = problem.movables[m].item;
        let Some(placed) = base.placed_item(item) else { continue };
        if from == to || no_room.contains(&m) { continue }
        moved.push(item);
        if from.side != to.side {
            ops.push(BoardOp::SetField { item, field: Field::Side(to.side) });
        }
        if from.rot != to.rot {
            ops.push(BoardOp::SetField { item, field: Field::Rot(to.rot) });
        }
        if from.at != to.at {
            ops.push(BoardOp::SetField { item, field: Field::At(to.at) });
        }
        nets.extend(placed.pad_nets.iter().flatten().copied());
    }
    let before = ops.len();
    let rip = |locked: bool, origin: &Origin, net| !locked && matches!(origin, Origin::Solved { .. }) && nets.contains(&net);
    ops.extend(base.tracks.iter().filter(|t| rip(t.locked, &t.origin, t.net)).map(|t| BoardOp::Remove(t.id)));
    ops.extend(base.vias.iter().filter(|v| rip(v.locked, &v.origin, v.net)).map(|v| BoardOp::Remove(v.id)));
    let ripped = (ops.len() - before) as u32;
    let mut after = base.clone();
    if after.apply_all(&ops).is_ok() {
        let near: Vec<_> = moved.iter().filter_map(|&id| after.placed_item(id)).map(|p| p.bbox().inflate(LABEL_NEAR)).collect();
        let parts: Vec<_> = after.placed.iter().filter(|p| near.iter().any(|b| b.intersects(&p.bbox()))).map(|p| p.id).collect();
        ops.extend(arrange_references(&after, &parts, &[]).ops);
    }
    let metrics = PlaceMetrics {
        placed: (problem.movables.len() - no_room.len()) as u32,
        no_room: no_room.iter().map(|&m| problem.movables[m].comp).collect(),
        wirelength: Cost::new(problem, round.poses).terms().wirelength,
        overflow: round.overflow.unwrap_or(0),
        rounds: round.round as u32,
        ripped,
    };
    PlaceOffer { ops, metrics }
}
