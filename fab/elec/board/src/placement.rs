//! Placement geometry shared by board DRC and the placer. Spatial queries select candidates;
//! only positive polygon area counts, so abutting courtyards and keepouts are legal.

use crate::drc::{board_keepouts, mm3, DrcKeepout, ScopeBox, KEEPOUT_MESSAGE};
use crate::{Board, Placed, ARC_ERR};
use fab_elec_core::{Angle, BBox, Index, ItemId, LayerId, LayerSet, Nm, PolySet, Shape, Side, P};
use fab_elec_parts::Forbid;
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::sync::OnceLock;

/// An empty courtyard stays empty. DRC has no courtyard rule for such a footprint.
pub fn placed_courtyard(p: &Placed) -> PolySet {
    polygon_at(&p.footprint.courtyard, p.at, p.rot, p.side)
}

/// The part's body at a pose: its courtyard. With `boxes`, a footprint without one takes its
/// box: DRC has no rule for such a part, but the placer still keeps them apart.
pub fn body_at(p: &Placed, at: P, rot: Angle, side: Side, boxes: bool) -> PolySet {
    if p.footprint.courtyard.is_empty() {
        let b = p.footprint.bbox();
        if !boxes || b.is_empty() { return PolySet::new() }
        return polygon_at(&PolySet::rect(b), at, rot, side);
    }
    polygon_at(&p.footprint.courtyard, at, rot, side)
}

/// The copper of each pad on the outer layers at a pose, in the board frame.
fn pads_at(p: &Placed, at: P, rot: Angle, side: Side) -> impl Iterator<Item = Shape> + '_ {
    p.footprint.pads.iter().flat_map(|pad| {
        [LayerId::F_CU, LayerId::B_CU].into_iter().filter_map(|l| Some(pad.stack.shape_on(l)?.shape(pad.at, pad.rot)))
    }).map(move |s| {
        let s = if side == Side::Bottom { s.mirrored_x(0) } else { s };
        s.rotated_about(P::ZERO, rot).translated(at)
    })
}

/// The box of the part's pads about its origin, at a rotation and side.
pub fn pads_box(p: &Placed, rot: Angle, side: Side) -> BBox {
    pads_at(p, P::ZERO, rot, side).fold(BBox::EMPTY, |b, s| b.union(s.bbox()))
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
    side: Side,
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
    /// Placer mode: a part without a courtyard takes its footprint's box.
    boxes: bool,
}

impl<'a> PlacementIndex<'a> {
    pub fn new(board: &'a Board, scope: Option<BBox>) -> Self {
        Self::with_keepouts(board, scope, board_keepouts(board))
    }

    // DRC already transformed the keepouts for its copper checks. Take those polygons as-is.
    pub(crate) fn with_keepouts(board: &'a Board, scope: Option<BBox>, source: Vec<DrcKeepout>) -> Self {
        Self::build(board, scope, source, &BTreeSet::new(), false)
    }

    /// The placer's snapshot: the `moving` parts and the keepouts they own are out until
    /// `place` puts each back at its pose. A part without a courtyard takes its footprint's box.
    pub fn without(board: &'a Board, moving: &BTreeSet<ItemId>) -> Self {
        Self::build(board, None, board_keepouts(board), moving, true)
    }

    fn build(board: &'a Board, scope: Option<BBox>, source: Vec<DrcKeepout>, out: &BTreeSet<ItemId>, boxes: bool) -> Self {
        let courts: Vec<_> = board.placed.iter().filter_map(|part| {
            if out.contains(&part.id) || !scope.is_none_or_box(&part.bbox()) { return None }
            let area = body_at(part, part.at, part.rot, part.side, boxes);
            let bbox = area.bbox();
            (!area.is_empty() && scope.is_none_or_box(&bbox)).then_some(Courtyard { part, side: part.side, area, bbox })
        }).collect();
        let court_index = Index::build(courts.iter().enumerate().map(|(i, c)| (c.bbox, i)).collect());
        let keepouts: Vec<_> = source.into_iter().filter_map(|(owner, area, layers, forbid, side, z)| {
            if !forbid.has(Forbid::FOOTPRINTS) || out.contains(&owner) { return None }
            let Shape::Poly(area) = area else { return None };
            Some(Keepout { owner, area, layers, side, z })
        }).collect();
        Self { board, scope, courts, court_index, keepouts, keepout_index: OnceLock::new(), boxes }
    }

    fn keepout_index(&self) -> &Index<usize> {
        self.keepout_index.get_or_init(|| {
            Index::build(self.keepouts.iter().enumerate().map(|(i, k)| (k.area.bbox(), i)).collect())
        })
    }

    /// Put a part at a pose: queries then see its body there and the keepouts it owns.
    pub fn place(&mut self, id: ItemId, at: P, rot: Angle, side: Side) {
        let board: &'a Board = self.board;
        let Some(part) = board.placed_item(id) else { return };
        let area = body_at(part, at, rot, side, self.boxes);
        if !area.is_empty() {
            let bbox = area.bbox();
            self.court_index.insert(bbox, self.courts.len());
            self.courts.push(Courtyard { part, side, area, bbox });
        }
        for k in part.footprint.keepouts.iter().filter(|k| k.forbid.has(Forbid::FOOTPRINTS)) {
            let area = polygon_at(&k.area, at, rot, side);
            if let Some(index) = self.keepout_index.get_mut() {
                index.insert(area.bbox(), self.keepouts.len());
            }
            self.keepouts.push(Keepout { owner: id, area, layers: k.layers, side: Some(side), z: None });
        }
    }

    /// The boxes a part on `side` keeps clear of near `area`: the bodies on that side and the
    /// keepouts. They give a search its candidate spots; `pose_conflicts` decides each one.
    pub fn obstacle_boxes(&self, area: BBox, side: Side, mut f: impl FnMut(BBox)) {
        self.court_index.query(area, |b, i| {
            if self.courts[i].side == side { f(b) }
            ControlFlow::Continue(())
        });
        self.keepout_index().query(area, |b, _| {
            f(b);
            ControlFlow::Continue(())
        });
    }

    /// Everything the snapshot holds, bodies and keepouts.
    pub fn bounds(&self) -> BBox {
        self.court_index.bbox().union(self.keepout_index().bbox())
    }

    fn bodies_in(&self, keepout: &Keepout, hits: &mut Vec<KeepoutHit>) {
        self.court_index.query(keepout.area.bbox(), |_, i| {
            let c = &self.courts[i];
            hits.extend(keepout.hit(c.part, c.side, &c.area));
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
                    if let Some(at) = courtyard_hit(&a.area, a.side, &b.area, b.side) {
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
            let area = body_at(part, at, rot, side, self.boxes);
            let bbox = area.bbox();
            if !area.is_empty() && self.scope.is_none_or_box(&bbox) {
                self.keepout_index().query(bbox, |_, i| {
                    hits.extend(self.keepouts[i].hit(part, side, &area));
                    ControlFlow::Continue(())
                });
                self.court_index.query(bbox, |_, i| {
                    let c = &self.courts[i];
                    if c.part.id != id {
                        if let Some(at) = courtyard_hit(&area, side, &c.area, c.side) {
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

/// Where a part may sit on the board: its body inside the outline (a part fixed to an edge may
/// overhang it), its pads' copper inside the outline less the edge rule (DRC's edge clearance),
/// and its body clear of the board's holes on either side. DRC reports the first and the last
/// of these as nothing yet; the placer keeps all three.
pub struct Region {
    outline: PolySet,
    /// The outline when it is exactly a box: containment is then a box test.
    outline_box: Option<BBox>,
    inset: PolySet,
    inset_box: Option<BBox>,
    holes: Vec<PolySet>,
}

fn exact_box(set: &PolySet) -> Option<BBox> {
    let b = set.bbox();
    let area = b.width() as f64 * b.height() as f64;
    (!b.is_empty() && (set.area() - area).abs() <= area * 1e-12).then_some(b)
}

fn inside(a: &PolySet, region: &PolySet, b: Option<BBox>) -> bool {
    match b {
        Some(b) => b.contains_box(&a.bbox()),
        None => a.difference(region).area() <= 0.0,
    }
}

impl Region {
    /// None for a board with no outline: a part may go anywhere.
    pub fn new(board: &Board, edge: Nm) -> Option<Region> {
        if board.outline.is_empty() { return None }
        let outline = board.outline_polyset(ARC_ERR);
        let inset = outline.offset(-edge, ARC_ERR);
        let holes = board.holes.iter().map(|h| {
            Shape::Circle { c: h.at, r: h.pad.unwrap_or(0).max(h.drill) / 2 }.to_polyset(ARC_ERR)
        }).collect();
        Some(Region { outline_box: exact_box(&outline), inset_box: exact_box(&inset), outline, inset, holes })
    }

    pub fn outline_box(&self) -> BBox {
        self.outline.bbox()
    }

    /// The box the pads keep inside; empty when the edge rule leaves no room.
    pub fn inset_box(&self) -> BBox {
        self.inset.bbox()
    }

    pub fn hole_boxes(&self) -> impl Iterator<Item = BBox> + '_ {
        self.holes.iter().map(PolySet::bbox)
    }

    /// Whether `part` at this pose sits in the region.
    pub fn holds(&self, part: &Placed, at: P, rot: Angle, side: Side, edge_part: bool) -> bool {
        let body = body_at(part, at, rot, side, true);
        if !body.is_empty() {
            if !edge_part && !inside(&body, &self.outline, self.outline_box) { return false }
            let bbox = body.bbox();
            if self.holes.iter().any(|h| h.bbox().intersects(&bbox) && overlap(&body, h).is_some()) { return false }
        }
        let pads: Vec<Shape> = pads_at(part, at, rot, side).collect();
        let all = pads.iter().fold(BBox::EMPTY, |b, s| b.union(s.bbox()));
        if all.is_empty() || self.inset_box.is_some_and(|b| b.contains_box(&all)) { return true }
        if self.inset.is_empty() { return false }
        pads.iter().all(|s| {
            self.inset_box.is_some_and(|b| b.contains_box(&s.bbox()))
                || s.to_polyset(ARC_ERR).difference(&self.inset).area() <= 0.0
        })
    }
}
