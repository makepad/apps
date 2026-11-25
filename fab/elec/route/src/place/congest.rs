//! Routing demand and capacity at a proposed placement, in nm of track per cell, over all
//! copper layers. A positive-weight net spreads its original weighted half-perimeter over its
//! pin box (at least one pitch per axis), and charges one cell edge for every pin escape.
//! Overflow uses the calibrated fraction of capacity; peak uses the unscaled capacity.
//!
//! Capacity on each layer is the area inside the outline left free by all obstacles, divided
//! by pitch. Clearance-grown pad and hole boxes and track-keepout boxes approximate their shapes.
//! Courtyards and existing routes do not consume placement capacity. Outline arcs use chords within
//! 1 µm and polygon clipping rounds intersections to the board's integer nm grid.
//!
//! For a fixed board outline and copper stack the build costs O(pins + sum of cells in net
//! boxes + pads/keepouts + cells × layers). A sweep visits each obstacle face once and queries
//! each grid cell twice. Range operations descend at most 32 levels (nm coordinates). At an
//! irregular outline only boundary cells subdivide at obstacle coordinates: each straight
//! outline edge crosses each distinct x or y coordinate at most once. Boundary work also
//! scales with the outline's own complexity. Memory is linear in these inputs and the nonzero
//! net/cell contributions retained for hot-cell attribution. Nothing runs per frame.

use super::{PinRef, PlaceProblem, Pose};
use fab_elec_board::{drc::reaches_copper, resolve_rules, Board, RuleItem, RuleKey};
use fab_elec_core::{poly::ring_area2, BBox, ClassId, LayerId, NetId, Nm, PadIx, PolySet, Shape, P};
use fab_elec_parts::Forbid;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// The fraction of a cell's capacity a router fills: the highest clipped hand-route length over
/// positive capacity on the fully routed handheld (204 tracks) and ledavr (71) boards, measured at
/// `default_cell`. Handheld's cell centred at (25.2, 22.8) mm holds 17,710,778 nm of track at
/// 32,280,666 nm capacity, 0.549 (ledavr's highest is 0.336). Ledctl is partly routed (8 tracks)
/// and drum16-placed has none; both are left out. It holds at that cell size only: smaller cells
/// reach higher fractions (0.766 at half the size), so another size needs its own measurement.
pub const ETA: (i64, i64) = (17_710_778, 32_280_666);

#[derive(Debug, PartialEq, Eq)]
pub struct CongestionMap {
    pub cell: Nm,
    pub w: usize,
    pub h: usize,
    pub origin: P,
    pub demand: Vec<i64>,
    pub capacity: Vec<i64>,
    wire: Vec<Vec<(NetId, i64)>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct HotCell {
    pub at: P,
    pub over: i64,
    /// All contributing nets, greatest wire demand first, then lowest net ID.
    pub nets: Vec<(NetId, i64)>,
}

fn pitch_and_clearance(board: &Board) -> (Nm, Nm) {
    let rules = resolve_rules(board, None);
    let key = RuleKey { class: ClassId(0), item: RuleItem::Track };
    let clearance = rules.clearance(key, key, LayerId::F_CU);
    (rules.track_min(key.class) + clearance, clearance)
}

/// The map's cell, the size `ETA` was measured at: eight track pitches, at least 2 mm. At half
/// that, the clearance-grown boxes of fine-pitch pads merge, and cells that hold routed track show
/// no capacity (two on the hand-routed handheld, five on ledavr); at this size none do.
/// The track pitch: the default class's track width plus its clearance.
pub fn pitch(board: &Board) -> Nm {
    pitch_and_clearance(board).0
}

pub fn default_cell(board: &Board) -> Nm {
    pitch_and_clearance(board).0.saturating_mul(8).max(2_000_000)
}

impl CongestionMap {
    pub fn overflow(&self, i: usize) -> i64 {
        let allowed = i128::from(self.capacity[i]) * i128::from(ETA.0) / i128::from(ETA.1);
        (i128::from(self.demand[i]) - allowed).max(0) as i64
    }

    pub fn over(&self) -> i64 {
        (0..self.demand.len()).map(|i| self.overflow(i)).sum()
    }

    /// Exact demand/capacity at the peak, or 0/1 if no cell has positive capacity.
    pub fn peak(&self) -> (i64, i64) {
        self.demand.iter().copied().zip(self.capacity.iter().copied()).filter(|&(_, c)| c > 0).fold(
            (0, 1),
            |best, (d, c)| {
                if i128::from(d) * i128::from(best.1) > i128::from(best.0) * i128::from(c) {
                    (d, c)
                } else {
                    best
                }
            },
        )
    }

    pub fn center(&self, i: usize) -> P {
        let axis = |o: Nm, n: usize| {
            (i64::from(o) + n as i64 * i64::from(self.cell) + i64::from(self.cell) / 2).min(i64::from(Nm::MAX)) as Nm
        };
        P::new(axis(self.origin.x, i % self.w), axis(self.origin.y, i / self.w))
    }

    /// The k greatest overflows (or all cells on a smaller grid), ties by row, then column.
    pub fn hot(&self, k: usize) -> Vec<HotCell> {
        let mut worst: Vec<_> = (0..self.demand.len()).map(|i| (Reverse(self.overflow(i)), i)).collect();
        if k < worst.len() {
            worst.select_nth_unstable(k);
            worst.truncate(k);
        }
        worst.sort_unstable();
        worst
            .into_iter()
            .map(|(over, i)| {
                let mut nets = self.wire[i].clone();
                nets.sort_unstable_by_key(|&(net, amount)| (Reverse(amount), net));
                HotCell { at: self.center(i), over: over.0, nets }
            })
            .collect()
    }

    /// Row-major cell `i`'s box.
    pub fn cell_box(&self, i: usize) -> BBox {
        let at = |o: Nm, n: usize| (i64::from(o) + n as i64 * i64::from(self.cell)).min(i64::from(Nm::MAX)) as Nm;
        let min = P::new(at(self.origin.x, i % self.w), at(self.origin.y, i / self.w));
        let max = P::new(at(self.origin.x, i % self.w + 1), at(self.origin.y, i / self.w + 1));
        BBox::new(min, max)
    }

    /// The cells box `b` touches, row-major; a box beyond the grid touches its edge cells.
    pub fn cells_under(&self, b: BBox) -> impl Iterator<Item = usize> + '_ {
        let cell = i64::from(self.cell);
        let index = |v: Nm, o: Nm, n: usize| (i64::from(v) - i64::from(o)).div_euclid(cell).clamp(0, n as i64 - 1) as usize;
        let ((c0, c1), (r0, r1)) = if b.is_empty() || self.w * self.h == 0 {
            ((1, 0), (1, 0))
        } else {
            ((index(b.min.x, self.origin.x, self.w), index(b.max.x, self.origin.x, self.w)),
                (index(b.min.y, self.origin.y, self.h), index(b.max.y, self.origin.y, self.h)))
        };
        (r0..=r1).flat_map(move |r| (c0..=c1).map(move |c| r * self.w + c))
    }

    /// Wire demand by net in row-major cell i, excluding pin escapes.
    pub fn wire_in(&self, i: usize) -> &[(NetId, i64)] {
        &self.wire[i]
    }
}

fn obstacles(board: &Board, problem: &PlaceProblem, poses: &[Pose], clearance: Nm) -> Vec<Vec<BBox>> {
    let layers = board.stackup.copper();
    let mut boxes = vec![Vec::new(); layers.len()];
    let mut parts = board.placed.clone();
    let moved: BTreeMap<_, _> = problem.movables.iter().zip(poses).map(|(m, p)| (m.item, p)).collect();
    for part in &mut parts {
        if let Some(pose) = moved.get(&part.id) {
            (part.at, part.rot, part.side) = (pose.at, pose.rot, pose.side);
        }
    }
    for (&layer, out) in layers.iter().zip(&mut boxes) {
        let count = layers.len() as u8;
        for p in &parts {
            for i in 0..p.footprint.pads.len() {
                let pad = PadIx(i as u16);
                if let Some(shape) = p.pad_shape(pad, layer, count) {
                    out.push(shape.bbox().inflate(clearance));
                }
                if let Some(hole) = p.drill_hole(pad) {
                    out.push(hole.shape().bbox().inflate(clearance));
                }
            }
            for k in &p.footprint.keepouts {
                if k.forbid.has(Forbid::TRACKS) && k.layers.has(p.fp_layer(layer, count)) {
                    out.push(p.shape_to_board(&Shape::Poly(k.area.clone())).bbox());
                }
            }
        }
        for k in &board.keepouts {
            if k.forbid.has(Forbid::TRACKS) && reaches_copper(k.z) && k.layers.has(layer) {
                out.push(k.area.bbox());
            }
        }
        for h in &board.holes {
            out.push(BBox::point(h.at).inflate(h.drill.max(h.pad.unwrap_or(0)) / 2).inflate(clearance));
        }
    }
    boxes
}

// Sweep in x. A node's clock advances only while every ancestor is uncovered. Its children
// therefore need no visit when a large rectangle temporarily covers the whole interval.
#[derive(Clone, Copy, Default)]
struct Span {
    covers: i64,
    free: i64,
    last: i64,
    clock: i64,
    area: i128,
}

struct Sweep<'a> {
    ys: &'a [Nm],
    tree: Vec<Span>,
}

impl Sweep<'_> {
    fn init(&mut self, n: usize, a: usize, b: usize) {
        self.tree[n].free = i64::from(self.ys[b]) - i64::from(self.ys[a]);
        if b - a > 1 {
            let m = (a + b) / 2;
            self.init(2 * n, a, m);
            self.init(2 * n + 1, m, b);
        }
    }

    // A zero delta queries the cumulative free area without changing the mask.
    fn visit(&mut self, n: usize, a: usize, b: usize, lo: usize, hi: usize, now: i64, delta: i64) -> i128 {
        let span = &mut self.tree[n];
        let dt = now - span.last;
        span.area += i128::from(dt) * i128::from(span.free);
        if span.covers == 0 {
            span.clock += dt;
        }
        span.last = now;
        let mut area = 0;
        if lo <= a && b <= hi {
            if delta == 0 {
                return span.area;
            }
            span.covers += delta;
        } else {
            let clock = span.clock;
            let m = (a + b) / 2;
            if lo < m {
                area += self.visit(2 * n, a, m, lo, hi, clock, delta);
            }
            if m < hi {
                area += self.visit(2 * n + 1, m, b, lo, hi, clock, delta);
            }
        }
        if delta != 0 {
            self.tree[n].free = if self.tree[n].covers > 0 {
                0
            } else if b - a == 1 {
                i64::from(self.ys[b]) - i64::from(self.ys[a])
            } else {
                self.tree[2 * n].free + self.tree[2 * n + 1].free
            };
        }
        area
    }
}

#[derive(Clone, Copy)]
struct Tile {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

struct AreaQuery {
    tile: Tile,
    cell: usize,
    // A partial tile has no obstacle edge through its interior. Its free area is all or zero.
    partial_area2: Option<i128>,
    free: i128,
}

fn area2(p: &PolySet) -> i128 {
    p.rings().map(ring_area2).sum()
}

fn outline_queries(xs: &[Nm], ys: &[Nm], tile: Tile, cell: usize, outline: &PolySet, out: &mut Vec<AreaQuery>) {
    let Tile { x0, x1, y0, y1 } = tile;
    let bb = BBox::new(P::new(xs[x0], ys[y0]), P::new(xs[x1], ys[y1]));
    let clipped = outline.intersection(&PolySet::rect(bb));
    let area = area2(&clipped);
    if area == 0 {
        return;
    }
    let full = area == 2 * i128::from(bb.width()) * i128::from(bb.height());
    if full || (x1 - x0 == 1 && y1 - y0 == 1) {
        out.push(AreaQuery { tile, cell, partial_area2: (!full).then_some(area), free: 0 });
        return;
    }
    let (left, right) = if x1 - x0 >= y1 - y0 {
        let mid = (x0 + x1) / 2;
        (Tile { x1: mid, ..tile }, Tile { x0: mid, ..tile })
    } else {
        let mid = (y0 + y1) / 2;
        (Tile { y1: mid, ..tile }, Tile { y0: mid, ..tile })
    };
    outline_queries(xs, ys, left, cell, &clipped, out);
    outline_queries(xs, ys, right, cell, &clipped, out);
}

fn cuts(bounds: &[Nm], faces: impl Iterator<Item = Nm>) -> Vec<Nm> {
    let axis: BTreeSet<_> = bounds.iter().copied().chain(faces).collect();
    axis.into_iter().collect()
}

fn layer_capacity(gx: &[Nm], gy: &[Nm], boxes: Vec<BBox>, outline: &PolySet, rect: bool, pitch: Nm, capacity: &mut [i64]) {
    let mut boxes = boxes;
    boxes.retain_mut(|b| {
        b.min.x = b.min.x.max(gx[0]);
        b.max.x = b.max.x.min(gx[gx.len() - 1]);
        b.min.y = b.min.y.max(gy[0]);
        b.max.y = b.max.y.min(gy[gy.len() - 1]);
        b.min.x < b.max.x && b.min.y < b.max.y
    });
    let xs = cuts(gx, boxes.iter().flat_map(|b| [b.min.x, b.max.x]));
    let ys = cuts(gy, boxes.iter().flat_map(|b| [b.min.y, b.max.y]));
    let xi = |x| xs.binary_search(&x).unwrap();
    let yi = |y| ys.binary_search(&y).unwrap();
    let mut faces = vec![Vec::new(); xs.len()];
    for b in boxes {
        let range = (yi(b.min.y), yi(b.max.y));
        faces[xi(b.min.x)].push((range, 1));
        faces[xi(b.max.x)].push((range, -1));
    }
    let mut queries = Vec::new();
    let xx: Vec<_> = gx.iter().copied().map(xi).collect();
    let yy: Vec<_> = gy.iter().copied().map(yi).collect();
    for (row, y) in yy.windows(2).enumerate() {
        for (col, x) in xx.windows(2).enumerate() {
            let cell = row * (gx.len() - 1) + col;
            let tile = Tile { x0: x[0], x1: x[1], y0: y[0], y1: y[1] };
            if rect {
                queries.push(AreaQuery { tile, cell, partial_area2: None, free: 0 });
            } else {
                outline_queries(&xs, &ys, tile, cell, outline, &mut queries);
            }
        }
    }
    let mut ends = vec![Vec::new(); xs.len()];
    for (i, q) in queries.iter().enumerate() {
        ends[q.tile.x0].push((i, -1));
        ends[q.tile.x1].push((i, 1));
    }
    let last = ys.len() - 1;
    let mut sweep = Sweep { ys: &ys, tree: vec![Span::default(); 4 * ys.len()] };
    sweep.init(1, 0, last);
    for (i, &x) in xs.iter().enumerate() {
        let now = i64::from(x) - i64::from(xs[0]);
        for &((lo, hi), delta) in &faces[i] {
            sweep.visit(1, 0, last, lo, hi, now, delta);
        }
        for &(id, sign) in &ends[i] {
            let q = &mut queries[id];
            q.free += sign * sweep.visit(1, 0, last, q.tile.y0, q.tile.y1, now, 0);
        }
    }
    let mut sums = vec![0i128; capacity.len()];
    for q in queries {
        if q.free > 0 {
            sums[q.cell] += q.partial_area2.unwrap_or(2 * q.free);
        }
    }
    for (c, a) in capacity.iter_mut().zip(sums) {
        *c += (a / (2 * i128::from(pitch))) as i64;
    }
}

fn grid(lo: Nm, hi: Nm, cell: Nm) -> Vec<Nm> {
    let width = i64::from(hi) - i64::from(lo);
    if width <= 0 {
        return vec![lo];
    }
    let count = (width + i64::from(cell) - 1) / i64::from(cell);
    (0..=count).map(|i| (i64::from(lo) + i * i64::from(cell)).min(i64::from(hi)) as Nm).collect()
}

/// The map of `poses` in square cells of `cell` from the outline box's lower left. Overflow is
/// calibrated for `default_cell` (`ETA`).
pub fn congestion(board: &Board, problem: &PlaceProblem, poses: &[Pose], cell: Nm) -> CongestionMap {
    assert!(cell > 0 && poses.len() == problem.movables.len());
    let (pitch, clearance) = pitch_and_clearance(board);
    assert!(pitch > 0, "track pitch must be positive");
    let bb = board.outline_bbox();
    let gx = grid(bb.min.x, bb.max.x, cell);
    let gy = grid(bb.min.y, bb.max.y, cell);
    let (w, h) = (gx.len() - 1, gy.len() - 1);
    let mut map = CongestionMap {
        cell,
        w,
        h,
        origin: bb.min,
        demand: vec![0; w * h],
        capacity: vec![0; w * h],
        wire: vec![Vec::new(); w * h],
    };
    if w * h == 0 {
        return map;
    }
    let outline = board.outline_polyset(1000);
    let rect = area2(&outline) == 2 * i128::from(bb.width()) * i128::from(bb.height());
    for boxes in obstacles(board, problem, poses, clearance) {
        layer_capacity(&gx, &gy, boxes, &outline, rect, pitch, &mut map.capacity);
    }

    let index = |v: Nm, o: Nm, n: usize| ((i64::from(v) - i64::from(o)) / i64::from(cell)).clamp(0, n as i64 - 1) as usize;
    for net in problem.nets.iter().filter(|n| n.weight > 0) {
        let mut pins = BBox::EMPTY;
        for pin in &net.pins {
            let p = match *pin {
                PinRef::Fixed(p) => p,
                PinRef::Mov(i, pad) => problem.movables[i].pad_at(pad, poses[i]),
            };
            pins = pins.with(p);
            if bb.contains(p) {
                map.demand[index(p.y, bb.min.y, h) * w + index(p.x, bb.min.x, w)] += i64::from(cell);
            }
        }
        let length = net.wirelength(pins);
        if length == 0 {
            continue;
        }
        // Clip the spreading window to the grid and distribute the whole HPWL over it.
        let window = |a: Nm, b: Nm, lo: Nm, hi: Nm| {
            let extra = (i64::from(pitch) - (i64::from(b) - i64::from(a))).max(0);
            ((i64::from(a) - extra / 2).max(i64::from(lo)), (i64::from(b) + extra - extra / 2).min(i64::from(hi)))
        };
        let (x0, x1) = window(pins.min.x, pins.max.x, bb.min.x, bb.max.x);
        let (y0, y1) = window(pins.min.y, pins.max.y, bb.min.y, bb.max.y);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let area = i128::from(x1 - x0) * i128::from(y1 - y0);
        let mut remainder = 0;
        for y in index(y0 as Nm, bb.min.y, h)..=index((y1 - 1) as Nm, bb.min.y, h) {
            let dy = y1.min(i64::from(gy[y + 1])) - y0.max(i64::from(gy[y]));
            for x in index(x0 as Nm, bb.min.x, w)..=index((x1 - 1) as Nm, bb.min.x, w) {
                let dx = x1.min(i64::from(gx[x + 1])) - x0.max(i64::from(gx[x]));
                let share = i128::from(length) * i128::from(dx) * i128::from(dy) + remainder;
                remainder = share % area;
                let nm = (share / area) as i64;
                if nm > 0 {
                    map.demand[y * w + x] += nm;
                    map.wire[y * w + x].push((net.net, nm));
                }
            }
        }
    }
    map
}
