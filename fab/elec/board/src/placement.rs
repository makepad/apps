//! Placement geometry shared by board DRC and the placer. Spatial queries select candidates;
//! only positive polygon area counts, so abutting courtyards and keepouts are legal.

use crate::drc::{board_keepouts, mm3, DrcKeepout, ScopeBox, KEEPOUT_MESSAGE};
use crate::{Board, Placed};
use fab_elec_core::{Angle, BBox, Index, ItemId, LayerId, LayerSet, Nm, PolySet, Shape, Side, P};
use fab_elec_parts::Forbid;
use std::ops::ControlFlow;
use std::sync::OnceLock;

/// An empty courtyard stays empty. DRC has no courtyard rule for such a footprint.
pub fn placed_courtyard(p: &Placed) -> PolySet {
    polygon_at(&p.footprint.courtyard, p.at, p.rot, p.side)
}

fn polygon_at(poly: &PolySet, at: P, rot: Angle, side: Side) -> PolySet {
    let mirrored;
    let poly = if side == Side::Bottom {
        mirrored = poly.mirrored_x(0);
        &mirrored
    } else {
        poly
    };
    poly.rotated_about(P::ZERO, rot).translated(at)
}

/// Height bands must share positive length. An unspecified band spans every height.
pub fn bands_overlap(a: Option<(Nm, Nm)>, b: Option<(Nm, Nm)>) -> bool {
    match (a, b) {
        (Some((a0, a1)), Some((b0, b1))) => a0.max(b0) < a1.min(b1),
        _ => true,
    }
}

/// A finding relative to the queried part. Each id names the other item: for a moving
/// footprint's own keepout, `owner` is the owner of the courtyard that keepout reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    Courtyard { other: ItemId, at: P },
    Keepout { owner: ItemId, at: P, message: String },
}

struct Keepout {
    owner: ItemId,
    area: PolySet,
    layers: LayerSet,
    side: Option<Side>,
    z: Option<(Nm, Nm)>,
}

fn overlap(a: &PolySet, b: &PolySet) -> Option<P> {
    let common = a.intersection(b);
    (!common.is_empty() && common.area() > 0.0).then(|| common.bbox().center())
}

fn courtyard_hit(a: &PolySet, side: Side, b: &PolySet, other_side: Side) -> Option<P> {
    if side != other_side { return None }
    overlap(a, b)
}

// Keep both roles until after sorting: a footprint can both own and violate a keepout.
type KeepoutHit = (ItemId, ItemId, P, String);

impl Keepout {
    fn hit(&self, p: &Placed, side: Side, courtyard: &PolySet) -> Option<KeepoutHit> {
        let same_side = self.side.map_or_else(
            || self.layers.has(if side == Side::Top { LayerId::F_CU } else { LayerId::B_CU }),
            |s| s == side,
        );
        if p.id == self.owner || !same_side || !bands_overlap(self.z, p.body_z) { return None }
        let at = overlap(courtyard, &self.area)?;
        let message = match (p.body_z, self.z) {
            (Some((b0, b1)), Some((k0, k1))) => format!(
                "body {}-{} mm high reaches into the keepout's {}-{} mm band",
                mm3(b0), mm3(b1), mm3(k0), mm3(k1)
            ),
            _ => KEEPOUT_MESSAGE.into(),
        };
        Some((p.id, self.owner, at, message))
    }
}

fn dedup_keepouts(hits: &mut Vec<KeepoutHit>) {
    hits.sort();
    hits.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
}

struct Courtyard<'a> {
    part: &'a Placed,
    area: PolySet,
    bbox: BBox,
}

/// A snapshot of the board's placement geometry. The scope selects courtyards as in
/// incremental DRC. A keepout can reach an in-scope courtyard from outside the scope.
pub struct PlacementIndex<'a> {
    board: &'a Board,
    scope: Option<BBox>,
    courts: Vec<Courtyard<'a>>,
    court_index: Index<usize>,
    keepouts: Vec<Keepout>,
    // Whole-board DRC queries the courtyard tree for each keepout. Only pose queries need
    // the reverse index, so DRC keeps its original build cost even on a keepout-heavy board.
    keepout_index: OnceLock<Index<usize>>,
}

impl<'a> PlacementIndex<'a> {
    pub fn new(board: &'a Board, scope: Option<BBox>) -> Self {
        Self::with_keepouts(board, scope, board_keepouts(board))
    }

    // DRC already transformed the keepouts for its copper checks. Take those polygons as-is.
    pub(crate) fn with_keepouts(board: &'a Board, scope: Option<BBox>, source: Vec<DrcKeepout>) -> Self {
        let courts: Vec<_> = board.placed.iter().filter_map(|part| {
            if part.footprint.courtyard.is_empty() || !scope.is_none_or_box(&part.bbox()) { return None }
            let area = placed_courtyard(part);
            let bbox = area.bbox();
            (!area.is_empty() && scope.is_none_or_box(&bbox)).then_some(Courtyard { part, area, bbox })
        }).collect();
        let court_index = Index::build(courts.iter().enumerate().map(|(i, c)| (c.bbox, i)).collect());
        let keepouts: Vec<_> = source.into_iter().filter_map(|(owner, area, layers, forbid, side, z)| {
            if !forbid.has(Forbid::FOOTPRINTS) { return None }
            let Shape::Poly(area) = area else { return None };
            Some(Keepout { owner, area, layers, side, z })
        }).collect();
        Self { board, scope, courts, court_index, keepouts, keepout_index: OnceLock::new() }
    }

    fn bodies_in(&self, keepout: &Keepout, hits: &mut Vec<KeepoutHit>) {
        self.court_index.query(keepout.area.bbox(), |_, i| {
            let c = &self.courts[i];
            hits.extend(keepout.hit(c.part, c.part.side, &c.area));
            ControlFlow::Continue(())
        });
    }

    /// One witness per (body, keepout owner), in DRC order, before region filtering.
    pub fn keepout_pairs(&self) -> Vec<(ItemId, ItemId, P, String)> {
        let mut hits = Vec::new();
        for k in &self.keepouts {
            self.bodies_in(k, &mut hits);
        }
        dedup_keepouts(&mut hits);
        hits
    }

    /// Each pair once, smaller item id first, in DRC order.
    pub fn courtyard_pairs(&self) -> Vec<(&'a Placed, &'a Placed, P)> {
        let mut pairs = Vec::new();
        for (i, a) in self.courts.iter().enumerate() {
            self.court_index.query(a.bbox, |_, j| {
                let b = &self.courts[j];
                if j > i {
                    if let Some(at) = courtyard_hit(&a.area, a.part.side, &b.area, b.part.side) {
                        let (a, b) = if a.part.id <= b.part.id { (a, b) } else { (b, a) };
                        pairs.push((a.part, b.part, at));
                    }
                }
                ControlFlow::Continue(())
            });
        }
        pairs.sort_by_key(|(a, b, at)| (a.id, b.id, *at));
        pairs.dedup_by_key(|(a, b, _)| (a.id, b.id));
        pairs
    }

    /// Test one replacement pose against this snapshot. Both its courtyard and its own
    /// keepouts move. The part's old geometry can never conflict with the replacement.
    pub fn pose_conflicts(&self, id: ItemId, at: P, rot: Angle, side: Side) -> impl Iterator<Item = Conflict> {
        let mut hits = Vec::new();
        let mut courts = Vec::new();
        if let Some(part) = self.board.placed_item(id) {
            let area = polygon_at(&part.footprint.courtyard, at, rot, side);
            let bbox = area.bbox();
            if !area.is_empty() && self.scope.is_none_or_box(&bbox) {
                let keepout_index = self.keepout_index.get_or_init(|| {
                    Index::build(self.keepouts.iter().enumerate().map(|(i, k)| (k.area.bbox(), i)).collect())
                });
                keepout_index.query(bbox, |_, i| {
                    hits.extend(self.keepouts[i].hit(part, side, &area));
                    ControlFlow::Continue(())
                });
                self.court_index.query(bbox, |_, i| {
                    let c = &self.courts[i];
                    if c.part.id != id {
                        if let Some(at) = courtyard_hit(&area, side, &c.area, c.part.side) {
                            courts.push((c.part.id, at));
                        }
                    }
                    ControlFlow::Continue(())
                });
            }
            for k in part.footprint.keepouts.iter().filter(|k| k.forbid.has(Forbid::FOOTPRINTS)) {
                let moved = Keepout {
                    owner: id, area: polygon_at(&k.area, at, rot, side), layers: k.layers, side: Some(side), z: None,
                };
                self.bodies_in(&moved, &mut hits);
            }
        }
        dedup_keepouts(&mut hits);
        courts.sort_unstable();
        hits.into_iter().map(move |(body, owner, at, message)| Conflict::Keepout {
            owner: if owner == id { body } else { owner }, at, message,
        }).chain(courts.into_iter().map(|(other, at)| Conflict::Courtyard { other, at }))
    }
}
