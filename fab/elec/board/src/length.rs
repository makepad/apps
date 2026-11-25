//! Track centreline lengths and their circuit-declared matching tolerances.

use crate::{Board, Connectivity};
use std::collections::{HashMap, HashSet};
use fab_elec_core::{canon_struct, NetId, Nm, P};

/// A group of nets whose routed lengths must be within `tol` of the longest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LengthMatch {
    pub nets: Vec<NetId>,
    pub tol: Nm,
}
canon_struct!(LengthMatch { nets, tol });

/// Total centreline length, in whole nanometres (a total can exceed one board coordinate).
#[derive(Clone, Copy, Debug)]
pub struct NetLength {
    pub nm: i64,
    pub partial: bool,
    pub at: Option<P>,
}

/// The longest member (first in intent order on a tie) and the spread of the routed lengths.
#[derive(Clone, Copy, Debug)]
pub struct Comparison {
    pub reference: NetId,
    pub spread: i64,
    pub complete: bool,
}

/// Measure each requested or matched net once. A board without either skips the track pass.
/// Connectivity includes pads, pours and vias. Only track centrelines contribute distance.
pub fn net_lengths(board: &Board, conn: &Connectivity, requested: &[NetId]) -> HashMap<NetId, NetLength> {
    let mut sums: HashMap<_, (f64, Option<P>)> = board.length_matches.iter().flat_map(|m| &m.nets)
        .chain(requested).map(|&n| (n, (0.0, None))).collect();
    if sums.is_empty() { return HashMap::new() }
    for track in &board.tracks {
        if let Some((sum, at)) = sums.get_mut(&track.net) {
            at.get_or_insert(track.path.start);
            *sum += track.path.length();
        }
    }
    // No track can also mean fully connected through touching pads or a pour. Distinguish
    // that from a net with no board copper at all.
    let mut empty: HashSet<_> = sums.iter().filter(|(_, sum)| sum.1.is_none()).map(|(&n, _)| n).collect();
    if !empty.is_empty() {
        for cluster in &conn.clusters {
            for net in &cluster.nets { empty.remove(net); }
            if empty.is_empty() { break; }
        }
    }
    sums.into_iter().map(|(n, (sum, at))| (n, NetLength {
        at,
        nm: sum.round() as i64,
        partial: empty.contains(&n) || conn.unrouted.binary_search(&n).is_ok(),
    })).collect()
}

/// Readout shared by the Lengths list and the board read. A circuit pin may own several
/// pads, so branching counts logical pins, independently of how much copper joins them.
pub struct LengthReadout {
    pub lengths: HashMap<NetId, NetLength>,
    pub branched: HashSet<NetId>,
}

impl LengthReadout {
    pub fn new(board: &Board, circuit: &fab_elec_circuit::Circuit, conn: &Connectivity, requested: &[NetId]) -> Self {
        let lengths = net_lengths(board, conn, requested);
        let mut counts = HashMap::new();
        if !lengths.is_empty() {
            for comp in &circuit.comps {
                for &(_, n) in &comp.conns {
                    if lengths.contains_key(&n) { *counts.entry(n).or_insert(0usize) += 1; }
                }
            }
        }
        Self { lengths, branched: counts.into_iter().filter(|(_, count)| *count > 2).map(|(n, _)| n).collect() }
    }
}

impl LengthMatch {
    pub fn compare(&self, lengths: &HashMap<NetId, NetLength>) -> Option<Comparison> {
        let mut reference = *self.nets.first()?;
        let mut shortest = lengths.get(&reference)?.nm;
        let mut longest = shortest;
        let mut complete = true;
        for net in &self.nets {
            let length = lengths.get(net)?;
            complete &= !length.partial;
            shortest = shortest.min(length.nm);
            if length.nm > longest {
                longest = length.nm;
                reference = *net;
            }
        }
        Some(Comparison { reference, spread: longest - shortest, complete })
    }
}

/// Two decimal places for the board's millimetre readout.
pub fn mm_text(nm: i64) -> String {
    format!("{:.2} mm", nm as f64 / 1e6)
}

/// Give a near-limit difference enough decimal places to show which side of the tolerance it falls on.
pub fn difference_text(nm: i64, tol: Nm) -> (String, String) {
    let actual = nm as f64 / 1e6;
    let allowed = f64::from(tol) / 1e6;
    for precision in 2..=6 {
        let a = format!("{actual:.precision$} mm");
        let t = format!("{allowed:.precision$} mm");
        if nm == i64::from(tol) || a != t || precision == 6 { return (a, t); }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{connect, Anchor, Origin, Track};
    use fab_elec_core::{mm, BoardId, ItemId, LayerId, Path, P};

    #[test]
    fn line_and_semicircle_length() {
        let mut board = Board::new(BoardId(0), "line and arc");
        board.nets.push(crate::BoardNet { name: "A".into(), class: fab_elec_core::ClassId(0) });
        board.tracks.push(Track {
            id: ItemId(0), net: NetId(0), layer: LayerId::F_CU,
            w: mm(0.2), widths: None, ends: [Anchor::Free; 2], locked: false, origin: Origin::Authored,
            path: Path::new(P::ZERO).line(P::mm(3.0, 4.0)).arc(P::mm(4.0, 5.0), P::mm(5.0, 4.0)),
        });
        // A 3-4-5 triangle's hypotenuse plus half a circle of radius 1 mm.
        let expected = 5_000_000 + (std::f64::consts::PI * 1_000_000.0).round() as i64;
        assert_eq!(net_lengths(&board, &connect(&board, &[]), &[NetId(0)])[&NetId(0)].nm, expected);
    }
    #[test]
    fn matches_follow_connectivity_and_replace_remote_findings() {
        use crate::{drc, drc::drc_indexed, resolve_rules, BoardDelta, BoardNet, NetPair, PieceIndex};
        use fab_elec_circuit::CheckKind;
        use fab_elec_core::{ClassId, Contour, NetRef, Sel};

        let mut board = Board::new(BoardId(0), "lengths");
        board.outline.push(Contour::rect(P::ZERO, P::mm(20.0, 20.0), 0));
        let (p, n, q) = (NetId(0), NetId(1), NetId(2));
        for (i, (name, len)) in [("P", 8.0), ("N", 6.0), ("Q", 7.9)].into_iter().enumerate() {
            board.nets.push(BoardNet { name: name.into(), class: ClassId(0) });
            let y = 2.0 + i as f64;
            board.tracks.push(Track {
                id: ItemId(i as u32), net: NetId(i as u32), layer: LayerId::F_CU,
                w: mm(0.2), widths: None, ends: [Anchor::Free; 2], locked: false, origin: Origin::Authored,
                path: Path::new(P::mm(1.0, y)).line(P::mm(1.0 + len, y)),
            });
        }
        board.pairs.push(NetPair { p, n, gap: None });
        board.length_matches.push(LengthMatch { nets: vec![n, p], tol: mm(0.1) });
        let run = |board: &Board, prev: &[_]| {
            let conn = connect(board, &[]);
            let rules = resolve_rules(board, None);
            let full = drc(board, &conn, &rules, &[], None);
            let delta = BoardDelta::default();
            let indexed = drc_indexed(prev, &PieceIndex::build(board, &[]), board, &conn, &rules, &delta, &[]);
            let only = |rows: Vec<fab_elec_circuit::Violation>| rows.into_iter()
                .filter(|v| matches!(v.kind, CheckKind::Skew | CheckKind::Length)).collect::<Vec<_>>();
            let found = only(full.violations);
            assert_eq!(only(indexed), found);
            found
        };
        let broken = run(&board, &[]);
        let net = |net| Sel::Net(NetRef { board: BoardId(0), net });
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].kind, CheckKind::Skew);
        assert_eq!(broken[0].items, vec![net(p), net(n)]);
        board.length_matches[0].tol = mm(2.0);
        assert!(run(&board, &broken).is_empty(), "exactly at tolerance passes");
        board.length_matches[0] = LengthMatch { nets: vec![q, n, p], tol: mm(0.2) };
        let short = run(&board, &broken);
        assert_eq!(short.len(), 1);
        assert_eq!(short[0].kind, CheckKind::Length);
        assert_eq!(short[0].items, vec![net(n)]);
        assert!(short[0].message.contains("N is 2.00 mm shorter than P"));
        let mut island = board.tracks[2].clone();
        island.id = ItemId(3);
        island.path = island.path.translated(P::mm(0.0, 4.0));
        board.tracks.push(island);
        assert!(run(&board, &short).is_empty(), "one open member suspends the whole group");
        board.length_matches[0] = LengthMatch { nets: vec![p, q], tol: mm(0.1) };
        board.pairs[0].n = q;
        assert!(run(&board, &broken).is_empty(), "one open half suspends the pair");
    }

}
