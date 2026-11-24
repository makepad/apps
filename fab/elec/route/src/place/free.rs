//! The nearest legal spot for one part, against what stays put and what is placed so far.
//! Legal is the board's own definition: `PlacementIndex::pose_conflicts` (as DRC) and `Region`.

use super::Pose;
use fab_elec_board::placement::{body_at, pads_box, PlacementIndex, Region};
use fab_elec_board::{resolve_rules, Board};
use fab_elec_core::{BBox, ItemId, Nm, P};
use std::collections::BTreeSet;

pub struct Free<'a> {
    board: &'a Board,
    index: PlacementIndex<'a>,
    region: Option<Region>,
    /// Parts fixed to an edge: their bodies may overhang the outline.
    edge: BTreeSet<ItemId>,
}

impl<'a> Free<'a> {
    /// Everything but `moving` is an obstacle; each moving part counts once it is `put`.
    pub fn new(board: &'a Board, moving: &BTreeSet<ItemId>, edge: BTreeSet<ItemId>) -> Self {
        let region = Region::new(board, resolve_rules(board, None).edge());
        Self { board, index: PlacementIndex::without(board, moving), region, edge }
    }

    pub fn fits(&self, id: ItemId, pose: Pose) -> bool {
        let Some(part) = self.board.placed_item(id) else { return false };
        self.region.as_ref().is_none_or(|r| r.holds(part, pose.at, pose.rot, pose.side, self.edge.contains(&id)))
            && self.index.pose_conflicts(id, pose.at, pose.rot, pose.side).next().is_none()
    }

    pub fn put(&mut self, id: ItemId, pose: Pose) {
        self.index.place(id, pose.at, pose.rot, pose.side);
    }

    /// The legal spot nearest `pose.at` for the part at that rotation and side, by squared
    /// distance, ties by (y, x); None when the board has no room for it.
    ///
    /// The search grows a square window round the wanted point. The candidates in a window are
    /// the wanted point's own x and y crossed with every spot where the part's box abuts an
    /// obstacle's box or the region's edge: for box-shaped parts and obstacles the nearest legal
    /// spot is always one of those, so a part lands flush. A lattice at `grid` (coarser as the
    /// window grows) covers round and odd shapes. Each candidate is judged by `fits`; the first
    /// legal one in distance order wins. Cost: per window, O(k^2 log k) for k obstacles in it,
    /// times one exact test per candidate tried.
    pub fn nearest(&self, id: ItemId, pose: Pose, grid: Nm) -> Option<P> {
        if self.fits(id, pose) { return Some(pose.at) }
        let part = self.board.placed_item(id)?;
        let want = pose.at;
        let body = body_at(part, P::ZERO, pose.rot, pose.side, true).bbox();
        let body = if body.is_empty() { BBox::point(P::ZERO) } else { body };
        let pads = pads_box(part, pose.rot, pose.side);
        // Past `reach` the window holds everything: no obstacle or edge is left to find.
        let world = self.region.as_ref().map_or(BBox::EMPTY, Region::outline_box).union(self.index.bounds()).union(BBox::point(want));
        let world = BBox::new(world.min.sub(body.max), world.max.sub(body.min));
        let reach = [world.min, world.max, P::new(world.min.x, world.max.y), P::new(world.max.x, world.min.y)].iter()
            .map(|c| (f64::from(c.x) - f64::from(want.x)).hypot(f64::from(c.y) - f64::from(want.y)).ceil() as i64).max().unwrap_or(0);
        let grid = i64::from(grid.max(1));
        let mut tried = -1i128;
        let mut r = (grid * 8).max(500_000);
        loop {
            let (mut xs, mut ys) = (vec![want.x], vec![want.y]);
            let mut abut = |o: BBox, own: BBox| {
                xs.extend([o.min.x - own.max.x, o.max.x - own.min.x]);
                ys.extend([o.min.y - own.max.y, o.max.y - own.min.y]);
            };
            let r32 = r.min(i64::from(i32::MAX / 4)) as Nm;
            let window = BBox::new(P::new(want.x.saturating_sub(r32), want.y.saturating_sub(r32)), P::new(want.x.saturating_add(r32), want.y.saturating_add(r32)));
            let near = BBox::new(window.min.add(body.min), window.max.add(body.max));
            self.index.obstacle_boxes(near, pose.side, |o| abut(o, body));
            if let Some(region) = &self.region {
                region.hole_boxes().filter(|h| h.intersects(&near)).for_each(|h| abut(h, body));
                // Inside an edge, the body's far side and the pads' far side abut it from within.
                for (edge, own) in [(region.outline_box(), body), (region.inset_box(), pads)] {
                    if edge.is_empty() || own.is_empty() { continue }
                    xs.extend([edge.min.x - own.min.x, edge.max.x - own.max.x]);
                    ys.extend([edge.min.y - own.min.y, edge.max.y - own.max.y]);
                }
            }
            let step = (r / 8).max(grid);
            let lattice = |lo: Nm, hi: Nm| (i64::from(lo).div_euclid(step)..=i64::from(hi).div_euclid(step)).map(move |k| (k * step) as Nm);
            let mut points: Vec<(i128, Nm, Nm)> = Vec::new();
            let mut keep = |x: Nm, y: Nm| {
                let (dx, dy) = (i128::from(x) - i128::from(want.x), i128::from(y) - i128::from(want.y));
                let d = dx * dx + dy * dy;
                if d > tried && d <= i128::from(r) * i128::from(r) { points.push((d, y, x)) }
            };
            xs.sort_unstable();
            xs.dedup();
            ys.sort_unstable();
            ys.dedup();
            let (xs, ys) = (in_window(&xs, window.min.x, window.max.x), in_window(&ys, window.min.y, window.max.y));
            for &x in xs {
                for &y in ys {
                    keep(x, y);
                }
            }
            for x in lattice(window.min.x, window.max.x) {
                for y in lattice(window.min.y, window.max.y) {
                    keep(x, y);
                }
            }
            points.sort_unstable();
            points.dedup();
            if let Some(&(_, y, x)) = points.iter().find(|&&(_, y, x)| self.fits(id, Pose { at: P::new(x, y), ..pose })) {
                return Some(P::new(x, y));
            }
            if r >= reach { return None }
            tried = i128::from(r) * i128::from(r);
            r *= 2;
        }
    }
}

fn in_window(sorted: &[Nm], lo: Nm, hi: Nm) -> &[Nm] {
    let a = sorted.partition_point(|&v| v < lo);
    let b = sorted.partition_point(|&v| v <= hi);
    &sorted[a..b]
}
