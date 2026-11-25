//! What holds parts together beyond their nets: the block instance each part belongs to, the
//! decoupling capacitor each IC power pin gets, and the circuit's `near` intents.

use super::{PinRef, PlaceProblem};
use fab_elec_board::Board;
use fab_elec_circuit::{Circuit, Intent, NetKind, Target};
use fab_elec_core::{CompId, Nm, PadIx};
use fab_elec_parts::{PartKind, PinKind};
use std::collections::{BTreeMap, BTreeSet};

/// A point a part is pulled to once the part it names stands on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    /// A pad: a movable's (placed once that movable is) or a fixed part's.
    Pad(PinRef),
    /// A movable's anchor.
    Part(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clusters {
    /// Each movable's cluster: its block instance, numbered in the order of first movable.
    pub of: Vec<usize>,
    /// Each movable's pulls, strongest first, each with the movable's own pad it pulls when one is
    /// named and, for a `near` intent, the most it allows: its IC power pin (on its power pad) for
    /// a decoupling capacitor, then the other ends of its `near` intents.
    pub pulls: Vec<Vec<(Pull, Option<PadIx>, Option<Nm>)>>,
    /// The inferred decoupling pairs as (capacitor, IC), for the answer: a wrong guess shows.
    pub decoupling: Vec<(CompId, CompId)>,
}

/// O(parts x pins). Decoupling: a two-pad capacitor between a power net and a ground net takes
/// an unclaimed power-in pad on that power net, preferring an IC in its own block, then by
/// (IC, pad); capacitors go in `CompId` order, so the pairing is deterministic. A capacitor the
/// circuit puts `near` parts pairs only with one of those: the written intent says where it
/// belongs (a regulator's output capacitor is not the MCU's decoupling).
pub fn clusters(board: &Board, circuit: &Circuit, problem: &PlaceProblem) -> Clusters {
    let movable: BTreeMap<CompId, usize> = problem.movables.iter().enumerate().map(|(i, m)| (m.comp, i)).collect();
    let comp = |c: CompId| circuit.comps.get(c.ix()).filter(|k| k.id == c);
    let mut blocks = BTreeMap::new();
    let of = problem.movables.iter().map(|m| {
        let block = comp(m.comp).map(|k| k.block);
        let next = blocks.len();
        *blocks.entry(block).or_insert(next)
    }).collect();
    let mut pulls = vec![Vec::new(); problem.movables.len()];

    // Power-in pads by net, as (IC, its block, pad, pull).
    let kind = |net: fab_elec_core::NetId| circuit.nets.get(net.ix()).map(|n| n.kind);
    let mut power_pads: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for part in &board.placed {
        let Some(k) = comp(part.comp) else { continue };
        if !matches!(k.part.kind, PartKind::Mcu | PartKind::Ic | PartKind::Regulator) { continue }
        for (i, (pad, net)) in part.footprint.pads.iter().zip(&part.pad_nets).enumerate() {
            let Some(net) = *net else { continue };
            let power_in = k.part.pins.iter().any(|pin| pin.kind == PinKind::PowerIn && pin.pads.contains(&pad.no));
            if !power_in || kind(net) != Some(NetKind::Power) { continue }
            let pull = match movable.get(&part.comp) {
                Some(&m) => Pull::Pad(PinRef::Mov(m, PadIx(i as u16))),
                None => Pull::Pad(PinRef::Fixed(part.to_board(pad.at))),
            };
            power_pads.entry(net).or_default().push((part.comp, k.block, i, pull));
        }
    }
    // The parts each part is written `near`.
    let part_of = |t: &Target| match *t { Target::Comp(c) | Target::Pin(c, _) => Some(c), Target::Block(_) => None };
    let mut near_parts: BTreeMap<CompId, BTreeSet<CompId>> = BTreeMap::new();
    for intent in &circuit.intents {
        let Intent::Near { a, b, .. } = intent else { continue };
        let (Some(a), Some(b)) = (part_of(a), part_of(b)) else { continue };
        near_parts.entry(a).or_default().insert(b);
        near_parts.entry(b).or_default().insert(a);
    }
    let mut claimed = BTreeSet::new();
    let mut decoupling = Vec::new();
    for (m, mv) in problem.movables.iter().enumerate() {
        let Some(k) = comp(mv.comp) else { continue };
        let nets: Vec<_> = mv.pad_nets.iter().flatten().copied().collect();
        if k.part.kind != PartKind::Capacitor || mv.pad_nets.len() != 2 || nets.len() != 2 { continue }
        let Some(&power) = nets.iter().find(|&&n| kind(n) == Some(NetKind::Power)) else { continue };
        let own = mv.pad_nets.iter().position(|&n| n == Some(power)).map(|i| PadIx(i as u16));
        if !nets.iter().any(|&n| kind(n) == Some(NetKind::Ground)) { continue }
        let Some(pads) = power_pads.get(&power) else { continue };
        let written = near_parts.get(&mv.comp);
        let pick = pads.iter().filter(|p| !claimed.contains(&(p.0, p.2)) && written.is_none_or(|w| w.contains(&p.0)))
            .min_by_key(|p| (p.1 != k.block, p.0, p.2));
        if let Some(&(ic, _, pad, pull)) = pick {
            claimed.insert((ic, pad));
            pulls[m].push((pull, own, None));
            decoupling.push((mv.comp, ic));
        }
    }

    // `near(a, b)`: each end pulls the other.
    let end = |t: &Target| -> Option<(Pull, Option<PadIx>)> {
        let (c, pin) = match *t {
            Target::Comp(c) => (c, None),
            Target::Pin(c, p) => (c, Some(p)),
            Target::Block(_) => return None,
        };
        let pad = pin.and_then(|p| {
            let k = comp(c)?;
            let no = k.part.pins.get(p.ix())?.pads.first()?;
            let part = board.placed_of(c)?;
            Some(PadIx(part.footprint.pads.iter().position(|pad| &pad.no == no)? as u16))
        });
        let pull = match (movable.get(&c), pad) {
            (Some(&m), Some(pad)) => Pull::Pad(PinRef::Mov(m, pad)),
            (Some(&m), None) => Pull::Part(m),
            (None, pad) => {
                let part = board.placed_of(c)?;
                Pull::Pad(PinRef::Fixed(pad.map_or(part.at, |pad| part.to_board(part.footprint.pads[pad.ix()].at))))
            }
        };
        Some((pull, pad))
    };
    for intent in &circuit.intents {
        let Intent::Near { a, b, max } = intent else { continue };
        let (Some(pa), Some(pb)) = (end(a), end(b)) else { continue };
        let own = |p: Pull| match p {
            Pull::Pad(PinRef::Mov(m, _)) | Pull::Part(m) => Some(m),
            Pull::Pad(PinRef::Fixed(_)) => None,
        };
        if let Some(m) = own(pa.0) { if own(pb.0) != Some(m) { pulls[m].push((pb.0, pa.1, Some(*max))) } }
        if let Some(m) = own(pb.0) { if own(pa.0) != Some(m) { pulls[m].push((pa.0, pb.1, Some(*max))) } }
    }
    Clusters { of, pulls, decoupling }
}
